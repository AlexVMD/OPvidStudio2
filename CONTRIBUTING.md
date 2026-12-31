# Contributing to OPvid Studio

English and Russian are both welcome. Read the [code of conduct](CODE_OF_CONDUCT.md). Search [issues](https://github.com/AlexVMD/OPvidStudio2/issues) first. For a large feature or a new runtime dependency, explain the user scenario and discuss the trade-offs before implementation.

1. Fork the project, create a branch from `main` and follow the [build guide](docs/BUILD.md). Use a temporary test profile.
2. Keep changes focused. Add a regression test for a fix. Check both languages after UI changes. Use small, synthetic fixtures.
3. Run the checks below from `opvid2` on Windows. Mention anything you could not verify.
4. Open a pull request describing the result and any effect on existing profiles or installed components.

```powershell
cargo fmt --check
cargo test --locked
cargo test --locked --no-default-features
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --no-default-features --all-targets -- -D warnings
.\scripts\check-components.ps1
```

Keep the lockfile current when changing dependencies. Document upstream versions, license terms and integrity checks for new components. Do not include executables, weights, API keys, cookies, user data, local paths or unredacted logs. Report security concerns [privately](SECURITY.md).
