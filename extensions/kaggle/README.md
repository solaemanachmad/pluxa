# Kaggle extension for Pluxa

This read-only extension reports the latest run status and the first 50 output-file entries for explicitly allowed Kaggle notebooks. The Hub exposes these as `kaggle-status` and `kaggle-files`. Private notebook metadata is available to Pluxa administrators when registered under the reserved slug `kaggle`.

## Development setup

- Install the official Kaggle CLI in the extension service's environment and provision Kaggle credentials to that service account using Kaggle's supported credential configuration. Grant only the notebook access it needs.
- Configure `PLUXA_KAGGLE_NOTEBOOKS` as a comma-separated list of exact `owner/slug` references and `PLUXA_KAGGLE_EXTENSION_TOKEN` as a random URL-safe bearer token of at least 32 characters. Store both credentials in the service environment or secret store.
- Start `python3 extensions/kaggle/server.py`. It listens on `127.0.0.1:8710` by default. For a containerized Hub, run the service on a private network reachable by the Hub and set `--bind` to the address inside that network. Use TLS if traffic crosses hosts.
- In the Pluxa Console, register slug `kaggle` with name `Kaggle Research`, the service's `/mcp` and `/health` URLs, and the extension bearer token. Keep the Kaggle credential on the extension service. Use the reserved slug to enforce the Hub's administrator-only policy.

The extension reads notebook status and output-file metadata. It does not submit or run notebooks, download output content, or save Pluxa artifacts.

[Kaggle CLI notebook command reference](https://github.com/Kaggle/kaggle-cli/blob/main/docs/kernels.md)
