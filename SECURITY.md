# Security

## Verify a Windows download / Проверка установщика

Get the EXE and its matching `.sha256` file from the [official release](https://github.com/AlexVMD/OPvidStudio2/releases/latest). Windows Authenticode signing is not used for this release. The unknown publisher prompt alone does not establish whether a file is safe.

Скачайте установщик и файл с расширением `.sha256` со страницы выпуска. Запустите команду в PowerShell в папке загрузки и сравните все 64 символа с опубликованной суммой.

```powershell
Get-FileHash -Algorithm SHA256 .\OPvid-Studio-2.0.6-Setup.exe
```

The entire hash must match. A matching checksum detects corruption or substitution relative to that reference. The in-app updater also checks the [signed release manifest](docs/UPDATES.md). If a hash differs or antivirus reports a detection, stop and report it. Keep Windows protections enabled.

При несовпадении контрольной суммы или предупреждении антивируса остановитесь. Не отключайте защиту и не добавляйте исключений.

## Report a vulnerability privately

We focus fixes on the latest stable Windows release. Use [Report a vulnerability](https://github.com/AlexVMD/OPvidStudio2/security/advisories/new). Include the affected version, component, impact, and minimal steps with synthetic data. Reports in Russian and English are welcome. If the form is unavailable, ask for a private contact in an issue without disclosing details.

Never attach credentials, session cookies, personal media, profile databases, crash dumps or unredacted logs. Do not publish vulnerability details in public issues while a fix is being coordinated.
