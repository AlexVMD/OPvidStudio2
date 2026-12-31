//! Pinned model data. On-demand runtime packages live in engines.rs.
//! Each Argos archive has a five-file allowlist, relative to tools/argos.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Id {
    Small,
    Base,
    SmallQ5,
    Tiny,
    Medium,
    LargeV3,
    LargeV3Q5,
    LargeV3Turbo,
    LargeV3TurboQ5,
    TinyAsr,
    TinyLatin,
    TinyFrDe,
    TinyPl,
    TinyTr,
    TinyJa,
    Silero,
    Argos,
    Nllb,
    E4b,
    MoE,
}

/// In the order of the list of models.
pub const ALL: [Id; 20] = [
    Id::LargeV3Turbo,
    Id::LargeV3,
    Id::LargeV3Q5,
    Id::LargeV3TurboQ5,
    Id::Medium,
    Id::Small,
    Id::SmallQ5,
    Id::Base,
    Id::Tiny,
    Id::TinyAsr,
    Id::TinyLatin,
    Id::TinyFrDe,
    Id::TinyPl,
    Id::TinyTr,
    Id::TinyJa,
    Id::Silero,
    Id::Argos,
    Id::Nllb,
    Id::E4b,
    Id::MoE,
];

#[derive(Debug, Clone, Copy)]
pub struct FileSpec {
    pub path: &'static str,
    pub size: u64,
    pub sha: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct Asset {
    pub url: &'static str,
    pub file: FileSpec,
    pub members: &'static [FileSpec],
}

impl Id {
    pub fn assets(self) -> &'static [Asset] {
        match self {
            Self::Small => SMALL,
            Self::Base => BASE,
            Self::SmallQ5 => SMALL_Q5,
            Self::Tiny => TINY,
            Self::Medium => MEDIUM,
            Self::LargeV3 => LARGE_V3,
            Self::LargeV3Q5 => LARGE_V3_Q5,
            Self::LargeV3Turbo => LARGE_V3_TURBO,
            Self::LargeV3TurboQ5 => LARGE_V3_TURBO_Q5,
            Self::TinyAsr => TINYASR,
            Self::TinyLatin => TINYLATIN,
            Self::TinyFrDe => TINYFRDE,
            Self::TinyPl => TINYPL,
            Self::TinyTr => TINYTR,
            Self::TinyJa => TINYJA,
            Self::Silero => SILERO,
            Self::Argos => ARGOS,
            Self::Nllb if cfg!(debug_assertions) => NLLB,
            Self::Nllb => &[],
            Self::E4b => E4B,
            Self::MoE => MOE,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Small => "Whisper Small",
            Self::Base => "Whisper Base",
            Self::SmallQ5 => "Whisper Small Q5_1",
            Self::Tiny => "Whisper Tiny",
            Self::Medium => "Whisper Medium",
            Self::LargeV3 => "Whisper Large-v3",
            Self::LargeV3Q5 => "Whisper Large-v3 Q5_0",
            Self::LargeV3Turbo => "Whisper Large-v3 Turbo",
            Self::LargeV3TurboQ5 => "Whisper Large-v3 Turbo Q5_0",
            Self::TinyAsr => "TinyASR",
            Self::TinyLatin => "TinyASR, испанский, итальянский, португальский",
            Self::TinyFrDe => "TinyASR, французский, немецкий",
            Self::TinyPl => "TinyASR, польский",
            Self::TinyTr => "TinyASR, турецкий",
            Self::TinyJa => "TinyASR, японский",
            Self::Silero => "Silero VAD 6.2.0",
            Self::Argos => "Argos 1.9",
            Self::Nllb => "NLLB-200, 600M",
            Self::E4b => "Gemma 4 E4B",
            Self::MoE => "Gemma 4 26B A4B",
        }
    }
}

pub(super) const fn file(path: &'static str, size: u64, sha: &'static str) -> FileSpec {
    FileSpec { path, size, sha }
}

const fn single(url: &'static str, file: FileSpec) -> Asset {
    Asset {
        url,
        file,
        members: &[],
    }
}

macro_rules! tiny_file {
    ($path:literal, $size:literal, $sha:literal) => {
        single(
            concat!("https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/", $path),
            file($path, $size, $sha),
        )
    };
}

const TINYASR: &[Asset] = &[
    tiny_file!(
        "en-ru-uk.tzf.gz",
        33400935,
        "5215d4e6c90b9c119f1267862d83833ba5b6ea9c28c5df4ebefe4265e26f2f53"
    ),
    tiny_file!(
        "silero_vad.onnx.gz",
        1936861,
        "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13"
    ),
    tiny_file!(
        "tinylid.bin.gz",
        3877996,
        "40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876"
    ),
];
const TINYLATIN: &[Asset] = &[tiny_file!(
    "en-es-it-pt.tzf.gz",
    32201841,
    "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20"
)];
const TINYFRDE: &[Asset] = &[tiny_file!(
    "fr-de.tzf.gz",
    32274593,
    "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226"
)];
const TINYPL: &[Asset] = &[tiny_file!(
    "pl-cs-sk.tzf.gz",
    31813763,
    "66ecf9a7b787e9dc77e8b1eb56357e38f309101ea8c531825b34961f8da891fd"
)];
const TINYTR: &[Asset] = &[tiny_file!(
    "tr-az.tzf.gz",
    31313496,
    "8c24de3262e4615cb0734a32be7ebf9e48eaddf60d9a9bfd4f95d16bb0691a78"
)];
const TINYJA: &[Asset] = &[tiny_file!(
    "ja.tzf.gz",
    38764152,
    "a45ae9ceefd835f445129186d305162ee40a2c7603b2c8bd762e4a51cbb303d7"
)];

const SMALL: &[Asset] = &[single(
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small.bin",
    file(
        "ggml-small.bin",
        487_601_967,
        "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    ),
)];

const BASE: &[Asset] = &[single(
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin",
    file(
        "ggml-base.bin",
        147_951_465,
        "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
    ),
)];

const SMALL_Q5: &[Asset] = &[single(
    "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
    file(
        "ggml-small-q5_1.bin",
        190_085_487,
        "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    ),
)];

// Git LFS size and SHA-256 from the same pinned whisper.cpp repository revision.
macro_rules! whisper {
    ($model:literal, $size:literal, $sha:literal) => {
        &[single(
            concat!("https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-", $model, ".bin"),
            file(concat!("ggml-", $model, ".bin"), $size, $sha),
        )]
    };
}
const TINY: &[Asset] = whisper!(
    "tiny",
    77_691_713,
    "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21"
);
const MEDIUM: &[Asset] = whisper!(
    "medium",
    1_533_763_059,
    "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208"
);
const LARGE_V3: &[Asset] = whisper!(
    "large-v3",
    3_095_033_483,
    "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2"
);
const LARGE_V3_Q5: &[Asset] = whisper!(
    "large-v3-q5_0",
    1_081_140_203,
    "d75795ecff3f83b5faa89d1900604ad8c780abd5739fae406de19f23ecd98ad1"
);
const LARGE_V3_TURBO: &[Asset] = whisper!(
    "large-v3-turbo",
    1_624_555_275,
    "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69"
);
const LARGE_V3_TURBO_Q5: &[Asset] = whisper!(
    "large-v3-turbo-q5_0",
    574_041_195,
    "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"
);

const SILERO: &[Asset] = &[single(
    "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin",
    file(
        "ggml-silero-v6.2.0.bin",
        885_098,
        "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987",
    ),
)];

const ARGOS: &[Asset] = &[
    Asset {
        url: "https://argos-net.com/v1/translate-en_ru-1_9.argosmodel",
        file: file(
            "translate-en_ru-1_9.zip",
            195_746_693,
            "591d743ae103752b88ffc38785c50421320f4eff93c8967e0d3d2e14d4e27811",
        ),
        members: &[
            file(
                "translate-en_ru-1_9/sentencepiece.model",
                943_491,
                "cdd7fd3f6b069cd1baa90d95682ec6851119ae0d734438ba85d3678b2f1e2a66",
            ),
            file(
                "translate-en_ru-1_9/metadata.json",
                255,
                "a40657925da1c25d98d8a6bc53c436a5b1179bd8771e016147d88587edf1b529",
            ),
            file(
                "translate-en_ru-1_9/model/shared_vocabulary.json",
                1_207_938,
                "5e39116c77f19b90841f9b0d0dbe4e38ecf6eadd43dff40ea1415104f441c720",
            ),
            file(
                "translate-en_ru-1_9/model/model.bin",
                214_346_964,
                "c262cce6a506447d4b3c7a899787694df13783340ba67f0df3ecbf046ae27924",
            ),
            file(
                "translate-en_ru-1_9/model/config.json",
                188,
                "3f1a3cc20b961c1fe0e6007e8ca663730c4a8b82fa54073fde03edf1402c6726",
            ),
        ],
    },
    Asset {
        url: "https://argos-net.com/v1/translate-ru_en-1_9.argosmodel",
        file: file(
            "translate-ru_en-1_9.zip",
            156_239_112,
            "e9ba8bf722d10a4a4c39f74289d5938fd47eac08dbe4ed0afd22d89445a5c3ac",
        ),
        members: &[
            file(
                "translate-ru_en-1_9/sentencepiece.model",
                953_634,
                "d324f59d3b5ba04d9b088e162b5e779e27a5eb72d56ec8e5e69a9efc1bf8f495",
            ),
            file(
                "translate-ru_en-1_9/metadata.json",
                255,
                "2034d666010673068722bc15af5bb8561173665872867c89a1b99695f0fb25d0",
            ),
            file(
                "translate-ru_en-1_9/model/shared_vocabulary.json",
                1_238_402,
                "32d134b048b6a27a48ba7fad9154976743b9bed9cbef7080b952108374d1cea1",
            ),
            file(
                "translate-ru_en-1_9/model/model.bin",
                170_495_176,
                "026d5f34266b4235c13fc29c665f151b88d0c1b02b0be7f87734fe9c511e20bc",
            ),
            file(
                "translate-ru_en-1_9/model/config.json",
                188,
                "3f1a3cc20b961c1fe0e6007e8ca663730c4a8b82fa54073fde03edf1402c6726",
            ),
        ],
    },
];

const NLLB: &[Asset] = &[
    single(
        "https://huggingface.co/entai2965/nllb-200-distilled-600M-ctranslate2/resolve/86876131d0a16b17ced0a5c558fdc3e4613ae545/LICENSE.model.md",
        file(
            "LICENSE.model.md",
            19_333,
            "a7950c0fed88e9a177617e3836e9dc0ae4f4a96e59b15c3706de38ace171aca4",
        ),
    ),
    single(
        "https://huggingface.co/entai2965/nllb-200-distilled-600M-ctranslate2/resolve/86876131d0a16b17ced0a5c558fdc3e4613ae545/config.json",
        file(
            "config.json",
            189,
            "4244772990e30069563e3ddfb4ad6dc95bdfd2ac3de667ea8858c9b0a8433fa8",
        ),
    ),
    single(
        "https://huggingface.co/entai2965/nllb-200-distilled-600M-ctranslate2/resolve/86876131d0a16b17ced0a5c558fdc3e4613ae545/shared_vocabulary.json",
        file(
            "shared_vocabulary.json",
            5_921_176,
            "af53bfd0e6f726209e7325e45b87ab3b14e5856f7d42d7b9be91de3287c45267",
        ),
    ),
    single(
        "https://huggingface.co/entai2965/nllb-200-distilled-600M-ctranslate2/resolve/86876131d0a16b17ced0a5c558fdc3e4613ae545/sentencepiece.bpe.model",
        file(
            "sentencepiece.bpe.model",
            4_852_054,
            "14bb8dfb35c0ffdea7bc01e56cea38b9e3d5efcdcb9c251d6b40538e1aab555a",
        ),
    ),
    single(
        "https://huggingface.co/entai2965/nllb-200-distilled-600M-ctranslate2/resolve/86876131d0a16b17ced0a5c558fdc3e4613ae545/model.bin",
        file(
            "model.bin",
            2_464_511_400,
            "c04fb4ea42229c5f43f645e73d49175d34c3e0883ee5b3b110cbb1612dd4bcda",
        ),
    ),
];

const E4B: &[Asset] = &[single(
    "https://huggingface.co/ggml-org/gemma-4-E4B-it-GGUF/resolve/8903cb408c7df39cde2ed15fac397e6d7be92951/gemma-4-E4B-it-Q4_0.gguf",
    file(
        "gemma-4-E4B-it-Q4_0.gguf",
        4_590_807_392,
        "a555b900214b477d8880e7832e0b8925e139b0159640036b09fe472b6f2097f2",
    ),
)];

const MOE: &[Asset] = &[single(
    "https://huggingface.co/ggml-org/gemma-4-26B-A4B-it-GGUF/resolve/1ca99aae748b4b01f609fa51eb23682ee5f00b85/gemma-4-26B-A4B-it-Q4_0.gguf",
    file(
        "gemma-4-26B-A4B-it-Q4_0.gguf",
        14_618_145_824,
        "d208665ab1cd3a69f7a9a4bc59430e8448c8093d9b06334f566ac59d6d504a03",
    ),
)];
