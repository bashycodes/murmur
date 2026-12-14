//! MP3, M4A (AAC), WebM and Ogg uploads, decoded by Windows Media
//! Foundation: no codec ships with Murmur. What a PC can decode is what
//! Windows has: MP3 and AAC everywhere (not N editions without the Media
//! Feature Pack), WebM/Opus on Windows 10+, Ogg only with the Store's Web
//! Media Extensions (in Windows 11 by default). Anything missing is
//! `unsupported_format`, as for a corrupt file.

use murmur_core::audio::{downmix, Resampler};
use windows::core::{IUnknown, Interface, HSTRING};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::UI::Shell::SHCreateMemStream;

use super::{check_format, unsupported, ApiError, Format, MAX_AUDIO_S};

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const UNREADABLE: &str = "This audio can't be decoded on this PC";

/// Undoes `CoInitializeEx` / `MFStartup` when the job ends (after every
/// MF object, which are declared later and so dropped first).
struct Started {
    com: bool,
    mf: bool,
}

impl Drop for Started {
    fn drop(&mut self) {
        unsafe {
            if self.mf {
                let _ = MFShutdown();
            }
            if self.com {
                CoUninitialize();
            }
        }
    }
}

/// `bytes` (sniffed as `format`) as 16 kHz mono PCM16. Blocking.
pub fn decode(bytes: &[u8], format: Format) -> Result<Vec<i16>, ApiError> {
    let bad = |_| unsupported(UNREADABLE);
    unsafe {
        let mut started = Started {
            com: CoInitializeEx(None, COINIT_MULTITHREADED).is_ok(),
            mf: false,
        };
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(bad)?;
        started.mf = true;

        let stream = SHCreateMemStream(Some(bytes)).ok_or_else(|| unsupported(UNREADABLE))?;
        let byte_stream = MFCreateMFByteStreamOnStream(&stream).map_err(bad)?;
        // The name's extension picks the handler; sniffing is the fallback.
        let name = HSTRING::from(match format {
            Format::Mp3 => "upload.mp3",
            Format::M4a => "upload.m4a",
            Format::WebM => "upload.webm",
            _ => "upload.ogg",
        });
        let mut kind = MF_OBJECT_INVALID;
        let mut source: Option<IUnknown> = None;
        MFCreateSourceResolver()
            .and_then(|r| {
                r.CreateObjectFromByteStream(
                    &byte_stream,
                    &name,
                    (MF_RESOLUTION_MEDIASOURCE.0
                        | MF_RESOLUTION_CONTENT_DOES_NOT_HAVE_TO_MATCH_EXTENSION_OR_MIME_TYPE.0)
                        as u32,
                    None,
                    &mut kind,
                    &mut source,
                )
            })
            .map_err(bad)?;
        let source: IMFMediaSource = source
            .ok_or_else(|| unsupported(UNREADABLE))?
            .cast()
            .map_err(bad)?;
        let reader = MFCreateSourceReaderFromMediaSource(&source, None).map_err(bad)?;
        reader
            .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)
            .and_then(|_| reader.SetStreamSelection(AUDIO, true))
            .map_err(|_| unsupported("The file has no audio"))?;
        // PCM16 at the file's own rate and channels; the decoder is whatever
        // Windows has for it.
        let want = MFCreateMediaType().map_err(bad)?;
        want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .and_then(|_| want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM))
            .and_then(|_| want.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16))
            .and_then(|_| reader.SetCurrentMediaType(AUDIO, None, &want))
            .map_err(bad)?;

        let mut fmt = pcm_format(&reader)?;
        let mut resampler = Resampler::new(fmt.0);
        let max = MAX_AUDIO_S as usize * murmur_core::config::SAMPLE_RATE;
        let mut out = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            reader
                .ReadSample(AUDIO, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(bad)?;
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err(unsupported(UNREADABLE));
            }
            // HE-AAC can reveal its real rate only after the first frame.
            if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                fmt = pcm_format(&reader)?;
                resampler = Resampler::new(fmt.0);
            }
            if let Some(s) = sample {
                let buf = s.ConvertToContiguousBuffer().map_err(bad)?;
                let (mut p, mut len) = (std::ptr::null_mut(), 0u32);
                buf.Lock(&mut p, None, Some(&mut len)).map_err(bad)?;
                let pcm: Vec<i16> = std::slice::from_raw_parts(p, len as usize)
                    .chunks_exact(2)
                    .map(|b| i16::from_le_bytes([b[0], b[1]]))
                    .collect();
                let _ = buf.Unlock();
                resampler.push(&downmix(&pcm, fmt.1 as usize), &mut out);
                if out.len() > max {
                    return Err(ApiError::new(400, "too_large", "Audio over 2 hours"));
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        // A header with no decodable frames is a broken file, not silence.
        if out.is_empty() {
            return Err(unsupported(UNREADABLE));
        }
        Ok(out)
    }
}

/// The reader's output (rate, channels), within the WAV limits: checked
/// before any sample is decoded.
unsafe fn pcm_format(reader: &IMFSourceReader) -> Result<(u32, u32), ApiError> {
    let t = reader
        .GetCurrentMediaType(AUDIO)
        .map_err(|_| unsupported(UNREADABLE))?;
    let rate = t.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0);
    let channels = t.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0);
    check_format(rate, channels)?;
    Ok((rate, channels))
}
