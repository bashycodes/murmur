# Nemotron against Parakeet in the owner's own use (2026-12-05, D143)

Question: after D140 and D142, does Nemotron streaming 0.6B hold up in
real dictation on Windows (1.14.0), next to Parakeet? The earlier findings
(`2026-12-05-nemotron-in-app.md`, `2026-12-05-nemotron-live-stream.md`)
used TTS clips; this is the owner's real speech. The dictated text itself is
not recorded here.

## Setup

* Windows app 1.14.0, Nemotron as This PC model, live streaming (D142).
* The data: 8 recent transcriptions in History (retries included), read by
  the owner:
  * 2 dictations of about 21-22 s each, made with Nemotron;
  * 4 History retries of those 2 clips on the same audio: per clip, once
    with Nemotron and once with Parakeet;
  * 2 other Parakeet dictations (11.5 s and 25.8 s), for latency only.
* Errors counted by the owner, reading the pasted text against what was
  said. No written reference, no computed WER.

## Results

| | Nemotron (dictation and retry) | Parakeet (retry) |
|---|---|---|
| Word errors or dropped words per clip | 4-6, on both runs | about 1 spelling slip |
| Kind of errors | misheard product names, dropped short words; one run dropped about 6 words | a spelling slip |
| release→paste | not recoverable (see gaps) | 2.2 s and 5.7 s on the two retries |

Other Parakeet dictations from the same History: 0.73 s release→paste on an
11.5 s clip, 4.2 s on a 25.8 s clip.

## Conclusion

Nemotron's live streaming made its wait short on the test clips (D142), but
on real speech it made several times Parakeet's errors, including whole
dropped words. The owner removed it (D143); Parakeet stays the English
model.

## Data gaps

* Nemotron's latency on these clips is lost: a History retry overwrites the
  row's latency, so the original dictation's timing is gone.
* History stores no per-row model, so which model produced a row is known
  only from the order of the owner's retries, not from the data.
* Two clips compared (6 transcriptions); the other 2 give Parakeet latency only.
