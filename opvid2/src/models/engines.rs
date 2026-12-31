//! Windows x64 runtimes. The source archives and every extracted member are
//! pinned. No Python, install scripts or executable files outside these lists.
use super::{
    Id,
    catalog::{Asset, file},
};
use std::path::{Path, PathBuf};

pub(super) struct Runtime {
    pub root: PathBuf,
    pub archives: &'static [Asset],
    pub shared_with: Option<Id>,
}

pub(super) fn runtime(id: Id, root: &Path) -> Option<Runtime> {
    // A signed component update has its own verification, activation and rollback.
    // Do not replace it with the baseline or delete its files.
    match id {
        Id::Argos if crate::updates::folder("ct2").is_none() => Some(Runtime {
            root: root.to_owned(),
            archives: CT2,
            shared_with: None,
        }),
        Id::E4b | Id::MoE if crate::updates::folder("llama").is_none() => Some(Runtime {
            root: root.with_file_name("b13810"),
            archives: LLAMA,
            shared_with: Some(if id == Id::E4b { Id::MoE } else { Id::E4b }),
        }),
        _ => None,
    }
}

pub(super) const WHEEL: &str = "ctranslate2-4.8.1.whl";

// Official PyPI x64 wheel as ZIP data only. No Python interpreter required.
// The DLL digests match scripts/build-ct2-bridge.ps1.
pub(super) const CT2: &[Asset] = &[Asset {
    url: "https://files.pythonhosted.org/packages/cb/e7/37da1a7500b57496a5269318c4f57962ea0c26dcac06b85222d7831acf00/ctranslate2-4.8.1-cp313-cp313-win_amd64.whl",
    file: file(
        WHEEL,
        19_220_784,
        "d52499f05a60a791aeadee28d609efa130142f376d1ea76b2b1c593bb01f8827",
    ),
    members: &[
        file(
            "libiomp5md.dll",
            1_614_192,
            "982233366b0afcda1e0f55a0b134097e35b779613f54ddb69e685e6cd06b755f",
        ),
        file(
            "ctranslate2.dll",
            59_294_720,
            "a26134c47079896fc046317a3aea22a64df6b63b8c51272748cd2cc406d8d668",
        ),
    ],
}];

// Same archives as scripts/prepare-llama.ps1. No RPC, CLI, benchmarks or converters.
pub(super) const LLAMA: &[Asset] = &[
    Asset {
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13810/cudart-llama-bin-win-cuda-12.4-x64.zip",
        file: file(
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            391443627,
            "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6",
        ),
        members: &[
            file(
                "cublas64_12.dll",
                100033536,
                "e40202fe4223c1cd2d2dce7beec59e1ed61c7801bd827309183be9b50e358f4c",
            ),
            file(
                "cublasLt64_12.dll",
                473551360,
                "2a896460bef60ed57ef32b0875812f355a6984e671d638bb632f5e8c1d7a831f",
            ),
            file(
                "cudart64_12.dll",
                553984,
                "d28e42265da7462162a54da6b7a99ea4fa2caf8139d862bb500db875d0b32dfc",
            ),
        ],
    },
    Asset {
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13810/llama-b13810-bin-win-cuda-12.4-x64.zip",
        file: file(
            "llama-b13810-bin-win-cuda-12.4-x64.zip",
            393076277,
            "a86ca76b4547d140fbd43d5410149126d15260302edc144d4f76548700269f32",
        ),
        members: &[
            file(
                "ggml-base.dll",
                892416,
                "2a93c6c265241b09300442464c905608c3d26b2cc71942043b5c7a431ab94a17",
            ),
            file(
                "ggml-cpu-alderlake.dll",
                1546752,
                "cd143072e0d404999467914f753c978c4e027c5594042c90704160b123dec117",
            ),
            file(
                "ggml-cpu-cannonlake.dll",
                1784320,
                "f0f903952d30781f2e39fee06a5ea2270add12065798f82e9ba003d606797ea1",
            ),
            file(
                "ggml-cpu-cascadelake.dll",
                1752064,
                "a56c61e6ac6bf794719320ebe422ce434198ec17ad5493a2ac49f0a2f0d34170",
            ),
            file(
                "ggml-cpu-cooperlake.dll",
                1761280,
                "374e5394ae74ae4dd981d860467231c54d4e3bf76702bdd8ec28ec18b7898737",
            ),
            file(
                "ggml-cpu-haswell.dll",
                1555456,
                "9a8d6f5171e3c03370e94e395c5d63ac93c228180d21b6be966f0c9608c796de",
            ),
            file(
                "ggml-cpu-icelake.dll",
                1762816,
                "c22c10aeede609246928ffb0ce7a5f225cc93a967ce67e1782c75f5cff96beec",
            ),
            file(
                "ggml-cpu-ivybridge.dll",
                1421824,
                "d583da074989e836f90cac3553a6e0a65f9d7540d9b7f55d00b4543e012d5be3",
            ),
            file(
                "ggml-cpu-piledriver.dll",
                1416704,
                "ccb4c45264d693e4c5aaa6374bf3ade83a5f51cd9e1e6e934280130cf978db2d",
            ),
            file(
                "ggml-cpu-sandybridge.dll",
                1393152,
                "bd0511031cd1736768700aa757d47248a1c60b0a1b32cbfea11e43c52cfb06ab",
            ),
            file(
                "ggml-cpu-sapphirerapids.dll",
                2041344,
                "34b7de819eb84364db81a9ecfa43e30798672bf2c639758f639bd92103656699",
            ),
            file(
                "ggml-cpu-skylakex.dll",
                1776128,
                "932611114eb58b2ec8a64c870396e2e4ffef37917e3a1bc0bb8b199f7f9227ad",
            ),
            file(
                "ggml-cpu-sse42.dll",
                1015808,
                "22a0e9039c61df8ff0ca40be63d24642f625f8bc66aa897c90db19b7146ab7ee",
            ),
            file(
                "ggml-cpu-x64.dll",
                1003008,
                "7723c3cec39593d010652a67ec857ea55dec3340865664d3da039823b4ed1490",
            ),
            file(
                "ggml-cpu-zen4.dll",
                1772032,
                "a45cc0094d67c0a6ed4ed12a4f8bfc2fc3f877bdeb98788121de55cd6e873fdd",
            ),
            file(
                "ggml-cuda.dll",
                800856064,
                "845680ca19b33ebd961c5c48f6402568a83da9feee1bad315a7989cd808fc6e7",
            ),
            file(
                "ggml.dll",
                78848,
                "6185c96943c4a9546c7b7cfa3c8126a778b1a758533ffc9585f557d63ee6ff58",
            ),
            file(
                "libomp.dll",
                856064,
                "1e4222f195d84e7355109d778e751dfe3c085e42c947f7fe3d7853181329dd40",
            ),
            file(
                "llama-common.dll",
                8985600,
                "ece6b7bf3cd8fd8428912141fe69fd93eeff9d2abb8a66d161f4ae99a80c90ad",
            ),
            file(
                "llama-server-impl.dll",
                10711040,
                "160706a2287fae18b042432a585c5ba65990bdfdeac29d790df703433e55af34",
            ),
            file(
                "llama-server.exe",
                10240,
                "688b8429f920d5fb1086d7fc48afa4d025180aa4d7a6ba87e88e21b9156a1e61",
            ),
            file(
                "llama.dll",
                4756992,
                "a1d8aab2f2e6a1507fef745bbacd844bbce0d99c25a0fa0efdce1bb7adaa0413",
            ),
            file(
                "mtmd.dll",
                3520512,
                "9c757d0245ec631b1dad179efbbc2e9286b7892d13ff21c9afb2e0858ebd4d92",
            ),
        ],
    },
];
