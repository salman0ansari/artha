# Local research highlights

`artha_local_notes::summarize(model, report_markdown, port)` asks a local model to choose up to five existing rows. Artha prints the original labels and values, not generated prose. Missing values remain unavailable. The report title, date, model name and SHA-256 of the exact Markdown identify the snapshot. The hash does not authenticate its source.

Use an already installed model on a **trusted local Ollama server**. [Disable cloud features](https://docs.ollama.com/faq#how-do-i-disable-ollamas-cloud-features) on the server, for example with `OLLAMA_NO_CLOUD=1`, and restart Ollama. Artha does not configure the server, pull a model, or contact it on startup.

1. Choose a current, unmodified Artha Markdown export of at most 64 KiB. Private portfolio exports are rejected. Review the data first: format checks cannot recognize every secret or sensitive value.
2. Choose a local model such as `model:tag` or `namespace/model:tag`. The only endpoint setting is an optional nonzero port on `127.0.0.1` (default `11434`). Artha ignores proxy and Ollama host settings.
3. On explicit invocation, Artha checks [Ollama’s experimental status endpoint](https://github.com/ollama/ollama/blob/main/api/client.go) with an empty `GET /api/status`. Unless the server reports `cloud.disabled: true`, the report stays unsent. Older servers without this check are unsupported.
4. One [generation request](https://docs.ollama.com/api/generate) sends the model name, fixed selection instructions and schema, report date, and numbered section, metric and value fields. It omits the title, source labels and path. The model can only return [structured row IDs](https://docs.ollama.com/capabilities/structured-outputs). Artha rejects incomplete generations, unknown or duplicate IDs, model mismatches and remote-model markers.

No redirects, retries or cloud fallback. Connection timeout: 2 seconds. Status timeout: 5 seconds. Both requests share a 90-second deadline. Limits: 4 KiB status, 96 KiB request, 256 KiB response including token metadata, 512 bytes of selection JSON.

Loopback and a status response do not authenticate the process or control its caching, logging or forwarding. A model can miss relevant rows. Check figures, dates and source coverage against the full report. Historical research only, not trading advice.

Run `cargo test --locked -p artha-local-notes` for synthetic loopback tests. No inference server is required.
