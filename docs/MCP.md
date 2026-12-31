# Connecting an MCP client

[Русская инструкция](MCP.ru.md) · [Supported video links](SOURCES.md)

After setup you can close the desktop app. Your client launches the separate server on demand. The agent can chain several operations for one source with `run_pipeline` and repeat the call for each link in a list.

OPvid runs a local Model Context Protocol server over standard input and output. Your client starts `opvid2-mcp.exe` with no arguments. There is no HTTP endpoint or port to configure. Use a trusted client under the same Windows account as OPvid.

## First connection

1. Include the MCP server when installing OPvid. Open **Settings → MCP** and copy the executable path. If the executable is missing, run Setup again and include the MCP component.
2. Enable external access. A new profile starts with access off. The switch saves immediately. Choose permissions separately and save them.
3. Configure a **stdio** server in the client. Use the copied absolute path as the command and an empty argument list. For clients that use `mcpServers`, replace the example path below. Escape Windows backslashes in JSON.

```json
{
  "mcpServers": {
    "opvid": {
      "command": "C:\\Apps\\OPvid Studio 2\\opvid2-mcp.exe",
      "args": []
    }
  }
}
```

4. Refresh the client's tool list. Call `capabilities` and `check_access` with `{}`. If the tool list is empty, check the external access switch and confirm both processes use the same profile. If the desktop uses `OPVID2_PROFILE_DIR`, pass that same absolute path in the server environment.

Grants apply to **all clients using that profile**. The server checks permissions on each request. Save changes in OPvid and refresh tool discovery after changing them. A busy desktop can delay or reject work.

## Grant only the operations you need

| Goal | Permissions and behavior |
| --- | --- |
| Inspect a local source | Choose the current OPvid working folders or one dedicated folder, then grant inspection. Use a base filename such as `lecture.wav`. Nested paths, links and overwriting existing results are rejected. |
| Process files | Enable conversion, transcription, translation or export individually. Grant result reading separately to expose text excerpts. A change to OPvid's working folders requires reviewing folder access again. |
| Download a public video | Enable downloads and network access. Use a [direct HTTPS link](SOURCES.md) to one video. Outside YouTube, omit query strings and fragments. YouTube credentials are never applied to those sites. URL inspection also requires inspection. Using saved YouTube access requires OPvid folders and a separate grant. |
| Translate online | Enable translation, network and cloud access, then set a character limit from 1 to 50,000. A cloud request must specify `"translator": "profile"` and `"cloud": true`. Provider charges may apply. Using the saved translation instruction requires OPvid folders and its own grant. |
| Manage models | Enable model access. Remote catalogs and installation each require their own grant and network access. Argos and Gemma require user agreement before `install_model` with `agree: true`. Removal needs permission and `confirm: true`. |
| Read or change preferences | Settings access exposes a limited set of processing defaults. Changes require a second grant. Diagnostics separately enables `check_components`. |

## Try the server without a model

With inspection and export enabled, save [the sample](https://github.com/AlexVMD/OPvidStudio2/raw/main/opvid2/fixtures/Прогулка.en.srt) as `walk.srt` directly in the approved folder, outside your OPvid profile. Close the desktop app and ask your agent to do the following.

> Inspect walk.srt with OPvid, export a plain transcript to walk.txt, wait for completion and tell me the output filename.

The client can use `inspect_source`, `export`, `wait_job` and `list_artifacts`. Use a fresh output name when repeating the test.

## Example workflow

Place `lecture.wav` directly in the approved folder and install the desired speech model. With inspection and transcription enabled, call `inspect_source` with `{"input":"lecture.wav"}`. Then call `transcribe` with

```json
{
  "input": "lecture.wav",
  "output": "lecture.srt",
  "language": "auto",
  "idempotency_key": "lecture-srt-01"
}
```

Keep the returned `job_id`. Pass it to `job_status` or `wait_job`, for example `{"job_id":1,"timeout_ms":5000}`. Each wait lasts at most ten seconds. Use `list_artifacts` for result names, URIs, sizes and hashes. With result reading enabled, an artifact URI can expose a TXT, SRT or VTT excerpt to the client.

After reconnecting, use `list_jobs` to recover the job ID. Repeating the same arguments and idempotency key retrieves the original job. Use `cancel_job` to request cancellation. Already saved files remain. Call `resume_job` only if the job reports `resumable: true`. For multi-step work, inspect the current `run_pipeline` schema in `tools/list` since available operations depend on your grants.
