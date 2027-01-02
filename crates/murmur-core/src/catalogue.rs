//! The models the apps can download (D31, D238): one list for Windows and
//! Android. No network code: Windows downloads with `model_download`, Android
//! with murmur-remote's `library`.
//!
//! [`CATALOG`]: the few models the local engines already load (a whisper.cpp
//! ggml file, a sherpa-onnx folder, or a llama.cpp GGUF), each file with its URL
//! pinned to a Hugging Face commit, its size and its SHA-256. Nothing else can
//! be downloaded: the apps take a catalogue id, never a URL.
//!
//! `tools/bundle/models_manifest.py` and `model_notice.py` read this file.

use crate::model_fit::Model;
use serde::Serialize;
use std::path::{Path, PathBuf};

pub const DEFAULT_MODEL_FILE: &str = "ggml-base.bin";
/// D12: Parakeet-TDT-0.6B-v2 int8 (sherpa-onnx), a model *directory*.
/// English only; faster and more accurate than whisper on this CPU tier.
pub const DEFAULT_PARAKEET_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8";
/// The Hebrew models' folders (docs/findings/2026-10-30-hebrew-model-pins.md),
/// the names `fetch-models.sh` and the murmur-core tests use too.
pub const ZIPFORMER_HE_DIR: &str = "zipformer2-66m-streaming-he-int8";
pub const PARAKEET_HE_DIR: &str = "parakeet-tdt-0.6b-v3-he-int8";
/// ivrit-ai whisper-large-v3-turbo q5_0 (`prefs.hebrew_model = ivrit_turbo`):
/// the Hebrew model for a PC with a GPU, a file in the models folder.
pub const IVRIT_TURBO_FILE: &str = "ggml-ivrit-large-v3-turbo-q5_0.bin";
/// D11: the cleanup model loaded when none is set. Qwen2.5 1.5B: 74 % vs 43 %
/// for the 0.5B on the 88-suite, p50 about 1 s on a laptop CPU.
pub const DEFAULT_LLM_FILE: &str = "qwen2.5-1.5b-instruct-q4_k_m.gguf";
/// The default before that. A PC that has only this file in the models
/// folder keeps loading it: nothing is migrated or deleted.
pub const LEGACY_LLM_FILE: &str = "qwen2.5-0.5b-instruct-q4_k_m.gguf";
/// The speaker-label model (D223).
pub const SPEAKERS_FILE: &str = "Nemotron-3-Diarization.q8_0.gguf";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelEngine {
    Whisper,
    Parakeet,
    /// sherpa-onnx online transducer (the Hebrew zipformer, D33/H2).
    #[serde(rename = "sherpa_online")]
    SherpaOnline,
    /// A GGUF instruct model for local AI cleanup (llama.cpp, `murmur_llm`).
    Llm,
    /// Speaker labels in meetings (NeMo-Speech.cpp, D223): not a speech
    /// model; used whenever it is there.
    Speakers,
}

#[derive(Debug)]
pub struct ModelFile {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

#[derive(Debug)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub title: &'static str,
    pub desc: &'static str,
    pub engine: ModelEngine,
    /// File name (whisper, GGUF) or folder name (sherpa) in the models folder.
    pub dest: &'static str,
    /// The model's page, for "Download links" and the confirm dialog.
    pub page: &'static str,
    /// `None`: a default model (the engine for every language). `Some("he")`:
    /// the model of that language's route (D33 `languages.he`).
    pub language: Option<&'static str>,
    /// Licence (from the model card) and the attribution its terms ask for;
    /// NOTICE lists the same (D80).
    pub license: Option<&'static str>,
    pub files: &'static [ModelFile],
    /// Files saved in the models folder itself, next to `dest`, that come
    /// with this model: the Hebrew models bring the language-ID model
    /// (`ggml-tiny-q5_1.bin`, H6/D34) so auto-detect can route to them.
    /// Shared by entries; one already there and intact is not fetched again.
    pub extras: &'static [ModelFile],
}

macro_rules! model_file {
    ($base:expr, $name:literal, $size:literal, $sha:literal) => {
        ModelFile {
            name: $name,
            url: concat!($base, $name),
            size: $size,
            sha256: $sha,
        }
    };
}

macro_rules! parakeet_base {
    () => {
        "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/1ab9323565ddb038682214b292f588070a538ce2/"
    };
}
// Parakeet-unified-en 0.6B int8 (D23: the server's English default, the
// phone's default English model). NVIDIA Open Model License.
macro_rules! parakeet_unified_base {
    () => {
        "https://huggingface.co/csukuangfj2/sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8-non-streaming/resolve/8c3a10fb13408c7a7054f6898958bf1c64a8d6c7/"
    };
}
macro_rules! zipformer_he_base {
    () => {
        "https://huggingface.co/ivrit-ai/zipformer2-66m-streaming-he/resolve/ee769a2a13b887f91572eec349458bfb0fe79e7a/sherpa-onnx/"
    };
}
macro_rules! parakeet_he_base {
    () => {
        "https://huggingface.co/krut42/voice-parakeet-he-int8/resolve/39de3b473bed626c7796c156d71adc66161ebfe1/"
    };
}
// ivrit-ai's Hebrew whisper-large-v3-turbo, q5_0. ivrit.ai publishes only
// the f16 ggml (1.6 GB); this repo's q5_0 is `whisper-quantize ... q5_0`
// of exactly that file (ivrit-ai/whisper-large-v3-turbo-ggml @ 2130c78e,
// SHA-256 c8090411…), byte-identical to the q5_0 the laptop bench made
// from it (docs/findings/2026-10-31-laptop-model-setup.md).
macro_rules! ivrit_turbo_base {
    () => {
        "https://huggingface.co/tagidu/ivrit-whisper-large-v3-turbo-ggml-quantized/resolve/540d7736f31952a65efbdff0dc41e2b4b086a197/"
    };
}
macro_rules! qwen05_base {
    () => {
        "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF/resolve/9217f5db79a29953eb74d5343926648285ec7e67/"
    };
}
macro_rules! qwen15_base {
    () => {
        "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF/resolve/91cad51170dc346986eccefdc2dd33a9da36ead9/"
    };
}
macro_rules! llama32_3b_base {
    () => {
        "https://huggingface.co/bartowski/Llama-3.2-3B-Instruct-GGUF/resolve/5ab33fa94d1d04e903623ae72c95d1696f09f9e8/"
    };
}
macro_rules! speakers_base {
    () => {
        "https://huggingface.co/nvidia/Nemotron-3-Diarization/resolve/52a432672732425e4c19765b9fec9b5810e6f4ba/"
    };
}
macro_rules! whisper_base {
    () => {
        "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/"
    };
}

/// Hashes are the Hugging Face LFS ids at the pinned commits (checked against
/// a download where noted in the findings) and equal
/// `murmur_protocol::library::CATALOGUE`'s (tested). Hebrew pins:
/// docs/findings/2026-10-30-hebrew-model-pins.md; cleanup GGUFs:
/// docs/findings/2026-10-30-cleanup-model-pins.md.
pub const CATALOG: &[CatalogEntry] = &[
    CatalogEntry {
        id: "parakeet-tdt-0.6b-v2-int8",
        title: "Parakeet TDT 0.6B",
        desc: "English · fastest",
        engine: ModelEngine::Parakeet,
        dest: DEFAULT_PARAKEET_DIR,
        page: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8",
        language: None,
        license: Some("CC-BY-4.0 · NVIDIA (nvidia/parakeet-tdt-0.6b-v2)"),
        extras: &[],
        files: &[
            model_file!(parakeet_base!(), "encoder.int8.onnx", 652_184_296, "a32b12d17bbbc309d0686fbbcc2987b5e9b8333a7da83fa6b089f0a2acd651ab"),
            model_file!(parakeet_base!(), "decoder.int8.onnx", 7_257_753, "b6bb64963457237b900e496ee9994b59294526439fbcc1fecf705b31a15c6b4e"),
            model_file!(parakeet_base!(), "joiner.int8.onnx", 1_739_080, "7946164367946e7f9f29a122407c3252b680dbae9a51343eb2488d057c3c43d2"),
            model_file!(parakeet_base!(), "tokens.txt", 9_384, "ec182b70dd42113aff6c5372c75cac58c952443eb22322f57bbd7f53977d497d"),
        ],
    },
    CatalogEntry {
        id: "whisper-base",
        title: "Whisper base",
        desc: "Many languages",
        engine: ModelEngine::Whisper,
        dest: DEFAULT_MODEL_FILE,
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-base.bin", 147_951_465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe")],
    },
    CatalogEntry {
        id: "whisper-small-q5_1",
        title: "Whisper small",
        desc: "Many languages · more accurate, slower",
        engine: ModelEngine::Whisper,
        dest: "ggml-small-q5_1.bin",
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-small-q5_1.bin", 190_085_487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb")],
    },
    CatalogEntry {
        id: "parakeet-unified-en-0.6b-int8",
        title: "Parakeet unified 0.6B",
        desc: "English · as accurate as TDT, keeps long dictations whole",
        engine: ModelEngine::Parakeet,
        dest: "sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8",
        page: "https://huggingface.co/csukuangfj2/sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8-non-streaming",
        language: None,
        license: Some("NVIDIA Open Model License · Licensed by NVIDIA Corporation under the NVIDIA Open Model License"),
        extras: &[],
        files: &[
            model_file!(parakeet_unified_base!(), "encoder.int8.onnx", 654_040_552, "6716910b7a0833997fec7a410494c995d70124001a0e9b66d6370d6aced577e0"),
            model_file!(parakeet_unified_base!(), "decoder.int8.onnx", 7_257_753, "a5e223392c90e75f8144cdb5eb95af7625db389e39edef2bd1a9c872b3298fe6"),
            model_file!(parakeet_unified_base!(), "joiner.int8.onnx", 1_735_860, "869f43f7d24595c55581ad3bf249a935fb8a71389fbdaa7504b9f46f93140f8a"),
            model_file!(parakeet_unified_base!(), "tokens.txt", 8_952, "dc0b4584ab2e4ddbf888425c076c61b736e7356a015250db7d307e6f1a8188ff"),
        ],
    },
    CatalogEntry {
        id: "whisper-base-en-q5_1",
        title: "Whisper base English",
        desc: "English only · small and fast",
        engine: ModelEngine::Whisper,
        dest: "ggml-base.en-q5_1.bin",
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-base.en-q5_1.bin", 59_721_011, "4baf70dd0d7c4247ba2b81fafd9c01005ac77c2f9ef064e00dcf195d0e2fdd2f")],
    },
    CatalogEntry {
        id: "whisper-base-q5_1",
        title: "Whisper base q5_1",
        desc: "Many languages · small and fast",
        engine: ModelEngine::Whisper,
        dest: "ggml-base-q5_1.bin",
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-base-q5_1.bin", 59_707_625, "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898")],
    },
    CatalogEntry {
        id: "whisper-tiny-en-q5_1",
        title: "Whisper tiny English",
        desc: "English only · fastest, basic quality",
        engine: ModelEngine::Whisper,
        dest: "ggml-tiny.en-q5_1.bin",
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-tiny.en-q5_1.bin", 32_166_155, "c77c5766f1cef09b6b7d47f21b546cbddd4157886b3b5d6d4f709e91e66c7c2b")],
    },
    CatalogEntry {
        id: "whisper-small-en-q5_1",
        title: "Whisper small English",
        desc: "English only · more accurate, slower",
        engine: ModelEngine::Whisper,
        dest: "ggml-small.en-q5_1.bin",
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-small.en-q5_1.bin", 190_098_681, "bfdff4894dcb76bbf647d56263ea2a96645423f1669176f4844a1bf8e478ad30")],
    },
    // Stock large-v3-turbo (D84): the multilingual whisper for a GPU, on a
    // PC (Vulkan) or as murmur-server's main or per-language engine (CUDA
    // image). About 25 s per clip on a 4-core CPU (docs/model-benchmarks.md).
    // Pinned from the HF API's LFS id (no download).
    CatalogEntry {
        id: "whisper-large-v3-turbo-q5_0",
        title: "Whisper large-v3 turbo",
        desc: "Many languages · most accurate · needs a GPU; slow on the CPU",
        engine: ModelEngine::Whisper,
        dest: "ggml-large-v3-turbo-q5_0.bin",
        page: "https://huggingface.co/ggerganov/whisper.cpp",
        language: None,
        license: Some("MIT · OpenAI Whisper, ggml by ggerganov/whisper.cpp"),
        extras: &[],
        files: &[model_file!(whisper_base!(), "ggml-large-v3-turbo-q5_0.bin", 574_041_195, "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2")],
    },
    CatalogEntry {
        id: ZIPFORMER_HE_ID,
        title: "Zipformer Hebrew",
        desc: "Hebrew · recommended, small and fast",
        engine: ModelEngine::SherpaOnline,
        dest: ZIPFORMER_HE_DIR,
        page: "https://huggingface.co/ivrit-ai/zipformer2-66m-streaming-he",
        language: Some("he"),
        license: Some("CC-BY-4.0 · Yakov Kolani / ivrit.ai"),
        extras: LID_FILES,
        files: &[
            model_file!(zipformer_he_base!(), "encoder.int8.onnx", 70_478_964, "6c6febcb74a09435315a1d872a6539f6e7fc2c333533f14c74edc0e85c49ffcd"),
            model_file!(zipformer_he_base!(), "decoder.int8.onnx", 1_049_105, "feb03e7c8aa761593a9284a6fa1e91259be3702de75f630062256c1a59c5a906"),
            model_file!(zipformer_he_base!(), "joiner.int8.onnx", 771_805, "1d2c6d8e6dabc5eb52de52e95718e9bdfbffbfe7ead3808fb5ffd74e83bd9cae"),
            model_file!(zipformer_he_base!(), "tokens.txt", 17_086, "e4ebb5e72a6aeef47437a55fa2308ebbedb7c51c557de7a89bf965c23ea9af4a"),
        ],
    },
    CatalogEntry {
        id: PARAKEET_HE_ID,
        title: "Parakeet Hebrew",
        desc: "Hebrew · larger alternative",
        engine: ModelEngine::Parakeet,
        dest: PARAKEET_HE_DIR,
        page: "https://huggingface.co/krut42/voice-parakeet-he-int8",
        language: Some("he"),
        license: Some("CC-BY-4.0 · NVIDIA (nvidia/parakeet-tdt-0.6b-v3), fine-tuned by thewh1teagle, int8 by krut42"),
        extras: LID_FILES,
        files: &[
            model_file!(parakeet_he_base!(), "encoder.int8.onnx", 653_215_173, "7eaf80bc88fccd579a7d3950c25e50e4c7935e5b037ec2aa1eee29bca5ca3981"),
            model_file!(parakeet_he_base!(), "decoder.int8.onnx", 12_494_234, "3a1d0bbf3e393909095f826b7719fdaef42cd2e0b8b95c54518034ecc4b7d246"),
            model_file!(parakeet_he_base!(), "joiner.int8.onnx", 7_008_293, "056c5464464b38a9cbacdccb6a9ff2114919780badb5c48e0f0260af7f91ccf2"),
            model_file!(parakeet_he_base!(), "tokens.txt", 107_590, "55a91c862d0a63e8b9587a3264ced4fc76943e66098468b4638e6a6c5642e364"),
        ],
    },
    // The most accurate Hebrew model when whisper runs on a GPU
    // (murmur_whisper_vulkan.dll): 20.5 % WER vs the zipformer's 27.2 % on 49
    // FLEURS clips, mean 0.97 s on the laptop's Arc 140V; about 13 s on a
    // laptop CPU (docs/findings/2026-10-31-laptop-model-setup.md).
    CatalogEntry {
        id: IVRIT_TURBO_ID,
        title: "ivrit.ai Whisper turbo",
        desc: "Hebrew · most accurate · needs a GPU (Vulkan); slow on the CPU",
        engine: ModelEngine::Whisper,
        dest: IVRIT_TURBO_FILE,
        page: "https://huggingface.co/tagidu/ivrit-whisper-large-v3-turbo-ggml-quantized",
        language: Some("he"),
        license: Some("Apache-2.0 · ivrit.ai (ivrit-ai/whisper-large-v3-turbo); q5_0 by Tagidu"),
        extras: LID_FILES,
        files: &[model_file!(ivrit_turbo_base!(), "ggml-ivrit-large-v3-turbo-q5_0.bin", 574_041_195, "6c1da92e8e41dd64b8cc402eee7eb7a433d2152567e1a4d9cf181fefcc67a572")],
    },
    // AI cleanup (llama.cpp GGUF). The 1.5B one is saved under the name the
    // app loads when no cleanup model is set (D11); the 0.5B was the default
    // before and is still loaded when it is the only one there.
    CatalogEntry {
        id: "qwen2.5-0.5b-instruct-q4_k_m",
        title: "Qwen2.5 0.5B Instruct",
        desc: "Fastest · misses many fixes",
        engine: ModelEngine::Llm,
        dest: LEGACY_LLM_FILE,
        page: "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct-GGUF",
        language: None,
        license: Some("Apache-2.0 · Qwen (Qwen/Qwen2.5-0.5B-Instruct-GGUF)"),
        extras: &[],
        files: &[model_file!(qwen05_base!(), "qwen2.5-0.5b-instruct-q4_k_m.gguf", 491_400_032, "74a4da8c9fdbcd15bd1f6d01d621410d31c6fc00986f5eb687824e7b93d7a9db")],
    },
    CatalogEntry {
        id: "qwen2.5-1.5b-instruct-q4_k_m",
        title: "Qwen2.5 1.5B Instruct",
        desc: "The default · the pick without a GPU (about 1 s on a laptop CPU)",
        engine: ModelEngine::Llm,
        dest: DEFAULT_LLM_FILE,
        page: "https://huggingface.co/Qwen/Qwen2.5-1.5B-Instruct-GGUF",
        language: None,
        license: Some("Apache-2.0 · Qwen (Qwen/Qwen2.5-1.5B-Instruct-GGUF)"),
        extras: &[],
        files: &[model_file!(qwen15_base!(), "qwen2.5-1.5b-instruct-q4_k_m.gguf", 1_117_320_736, "6a1a2eb6d15622bf3c96857206351ba97e1af16c30d7a74ee38970e434e9407e")],
    },
    // Best local quality inside the budget on a GPU (Vulkan): 80 % on the
    // 88-suite, p50 0.62 s on an Arc 140V iGPU; too slow on a CPU.
    // docs/findings/2026-10-30-laptop-model-benchmark.md.
    CatalogEntry {
        id: LLAMA32_3B_ID,
        title: "Llama 3.2 3B Instruct",
        desc: "Most accurate · needs a GPU (Vulkan); slow on the CPU",
        engine: ModelEngine::Llm,
        dest: "Llama-3.2-3B-Instruct-Q4_K_M.gguf",
        page: "https://huggingface.co/bartowski/Llama-3.2-3B-Instruct-GGUF",
        language: None,
        license: Some("Llama 3.2 Community License · Built with Llama"),
        extras: &[],
        files: &[model_file!(llama32_3b_base!(), "Llama-3.2-3B-Instruct-Q4_K_M.gguf", 2_019_377_696, "6c1a2b41161032677be168d354123594c0e6e67d2b9227c84f296ad037c728ff")],
    },
    // Who speaks when in a meeting's Others track (D223).
    CatalogEntry {
        id: SPEAKERS_ID,
        title: "Nemotron speaker labels",
        desc: "Speaker 1, 2, 3 in meetings",
        engine: ModelEngine::Speakers,
        dest: SPEAKERS_FILE,
        page: "https://huggingface.co/nvidia/Nemotron-3-Diarization",
        language: None,
        license: Some("OpenMDW-1.1 · NVIDIA (nvidia/Nemotron-3-Diarization)"),
        extras: &[],
        files: &[model_file!(speakers_base!(), "Nemotron-3-Diarization.q8_0.gguf", 107_012_128, "08456d9e22cd9a323c0364d98375f3746d6e68507ebb705cd46438c534c7a3a1")],
    },
];

/// Catalogue id of the speaker-label model.
pub const SPEAKERS_ID: &str = "nemotron-3-diarization-q8_0";

/// Catalogue id of Llama 3.2 3B (the GPU pick).
pub const LLAMA32_3B_ID: &str = "llama-3.2-3b-instruct-q4_k_m";

/// Every speech and cleanup model's row in the machine-class table (D117), in one
/// list: the first id listed for a model is the one its pick downloads
/// (setup's English row is Parakeet TDT, the Whisper row's default is
/// whisper base).
const TABLE: &[(&str, Model)] = &[
    ("parakeet-tdt-0.6b-v2-int8", Model::Parakeet),
    ("parakeet-unified-en-0.6b-int8", Model::Parakeet),
    ("whisper-base", Model::WhisperBase),
    ("whisper-base-en-q5_1", Model::WhisperBase),
    ("whisper-base-q5_1", Model::WhisperBase),
    ("whisper-tiny-en-q5_1", Model::WhisperTiny),
    ("whisper-small-q5_1", Model::WhisperSmall),
    ("whisper-small-en-q5_1", Model::WhisperSmall),
    ("whisper-large-v3-turbo-q5_0", Model::WhisperTurbo),
    (ZIPFORMER_HE_ID, Model::ZipformerHe),
    (PARAKEET_HE_ID, Model::ParakeetHe),
    (IVRIT_TURBO_ID, Model::IvritTurbo),
    ("qwen2.5-0.5b-instruct-q4_k_m", Model::Qwen05),
    ("qwen2.5-1.5b-instruct-q4_k_m", Model::Qwen15),
    (LLAMA32_3B_ID, Model::Llama3b),
];

/// The table's model for a catalogue entry ([`TABLE`]).
pub fn table_model(id: &str) -> Option<Model> {
    TABLE.iter().find(|(i, _)| *i == id).map(|&(_, m)| m)
}

/// The catalogue entry a table pick downloads ([`TABLE`]).
pub fn catalog_id(m: Model) -> &'static str {
    TABLE
        .iter()
        .find(|&&(_, t)| t == m)
        .map(|&(id, _)| id)
        .expect("every table model has a catalogue row")
}

/// The language-ID model the Hebrew entries bring along (H6/D34; hash and
/// size checked against a download, equal to the HF LFS id).
pub const LID_FILES: &[ModelFile] = &[model_file!(
    whisper_base!(),
    "ggml-tiny-q5_1.bin",
    32_152_673,
    "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7"
)];

/// Catalogue ids of the Hebrew models (`prefs.hebrew_model`).
pub const ZIPFORMER_HE_ID: &str = "zipformer-he-int8";
pub const PARAKEET_HE_ID: &str = "parakeet-tdt-0.6b-v3-he-int8";
pub const IVRIT_TURBO_ID: &str = "ivrit-whisper-large-v3-turbo-q5_0";

pub fn entry(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}

impl CatalogEntry {
    /// Bytes of everything a download fetches (model + extras).
    pub fn size(&self) -> u64 {
        self.all_files().map(|(f, _)| f.size).sum()
    }

    /// The model's files, then the extras (`true` = saved in the models
    /// folder itself).
    pub fn all_files(&self) -> impl Iterator<Item = (&'static ModelFile, bool)> {
        self.files
            .iter()
            .map(|f| (f, false))
            .chain(self.extras.iter().map(|f| (f, true)))
    }

    pub fn present(&self, models_dir: &Path, f: &ModelFile, extra: bool) -> bool {
        std::fs::metadata(self.file_path(models_dir, f, extra))
            .is_ok_and(|m| m.is_file() && m.len() == f.size)
    }

    /// The model and its extras are all there.
    pub fn complete(&self, models_dir: &Path) -> bool {
        self.all_files()
            .all(|(f, x)| self.present(models_dir, f, x))
    }

    /// Bytes a download would still fetch.
    pub fn missing(&self, models_dir: &Path) -> u64 {
        self.all_files()
            .filter(|(f, x)| !self.present(models_dir, f, *x))
            .map(|(f, _)| f.size)
            .sum()
    }

    pub fn is_dir(&self) -> bool {
        matches!(
            self.engine,
            ModelEngine::Parakeet | ModelEngine::SherpaOnline
        )
    }

    /// An AI cleanup model (Settings → AI cleanup), not a speech model.
    pub fn is_llm(&self) -> bool {
        self.engine == ModelEngine::Llm
    }

    /// A speech-to-text model (Settings → Speech to text).
    pub fn is_speech(&self) -> bool {
        !matches!(self.engine, ModelEngine::Llm | ModelEngine::Speakers)
    }

    /// Where the model ends up: the file, or the sherpa folder.
    pub fn dest_path(&self, models_dir: &Path) -> PathBuf {
        models_dir.join(self.dest)
    }

    pub fn file_path(&self, models_dir: &Path, f: &ModelFile, extra: bool) -> PathBuf {
        if extra {
            models_dir.join(f.name)
        } else if self.is_dir() {
            self.dest_path(models_dir).join(f.name)
        } else {
            self.dest_path(models_dir)
        }
    }

    /// Every model file present with its pinned size (cheap; the hash was
    /// checked when it was downloaded). Extras don't count: the model works
    /// without them ([`CatalogEntry::complete`]).
    pub fn installed(&self, models_dir: &Path) -> bool {
        self.files
            .iter()
            .all(|f| self.present(models_dir, f, false))
    }
}

/// Where every catalogue file starts from.
pub const HUGGING_FACE: &str = "huggingface.co";

/// https and a Hugging Face host (the catalogue's start URLs).
pub fn check_download_url(url: &str) -> Result<(), String> {
    let host = url
        .strip_prefix("https://")
        .and_then(|r| r.split(['/', '?', '#']).next())
        .unwrap_or_default();
    if host == HUGGING_FACE {
        Ok(())
    } else {
        Err(format!("not a model download URL: {url}"))
    }
}

/// Hosts a download may be redirected to: Hugging Face and its CDN.
pub fn redirect_host_ok(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == HUGGING_FACE || h.ends_with(".huggingface.co") || h.ends_with(".hf.co")
}
