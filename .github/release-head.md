Your Telegram, in every AI app.

## On a server

```sh
curl -fsSL https://tg-mcp.osoncode.uz/server.sh | sh
```

It needs Docker and a domain name, and downloads the ready image `ghcr.io/oson-code/tg-mcp`. The
[hosting guide](https://github.com/oson-code/tg-mcp/blob/main/docs/hosting.md) has every step.

## On your own computer

`curl -fsSL https://tg-mcp.osoncode.uz/install.sh | sh` (macOS and Linux) or
`irm https://tg-mcp.osoncode.uz/install.ps1 | iex` (Windows), or an archive:

| System | Download |
|---|---|
| macOS (Apple silicon) | [telegram-mcp-aarch64-apple-darwin.tar.gz](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-aarch64-apple-darwin.tar.gz) |
| macOS (Intel) | [telegram-mcp-x86_64-apple-darwin.tar.gz](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-x86_64-apple-darwin.tar.gz) |
| Linux x86_64 (glibc 2.39 or newer) | [telegram-mcp-x86_64-unknown-linux-gnu.tar.gz](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-x86_64-unknown-linux-gnu.tar.gz) |
| Linux ARM64 (glibc 2.39 or newer) | [telegram-mcp-aarch64-unknown-linux-gnu.tar.gz](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-aarch64-unknown-linux-gnu.tar.gz) |
| Linux x86_64, static (Alpine, older glibc) | [telegram-mcp-x86_64-unknown-linux-musl.tar.gz](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-x86_64-unknown-linux-musl.tar.gz) |
| Linux ARM64, static (Alpine, older glibc) | [telegram-mcp-aarch64-unknown-linux-musl.tar.gz](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-aarch64-unknown-linux-musl.tar.gz) |
| Windows x86_64 | [telegram-mcp-x86_64-pc-windows-msvc.zip](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-x86_64-pc-windows-msvc.zip) |
| Windows ARM64 | [telegram-mcp-aarch64-pc-windows-msvc.zip](https://github.com/oson-code/tg-mcp/releases/download/TAG/telegram-mcp-aarch64-pc-windows-msvc.zip) |

Then run the setup page,
which logs you in, asks which chats the assistant may use and connects your apps:

```sh
telegram-mcp-login --web
```

Each archive holds `telegram-mcp` (the server) and `telegram-mcp-login`; keep them in the same
folder. Checksums are in `SHA256SUMS`. More in the
[README](https://github.com/oson-code/tg-mcp#readme).

