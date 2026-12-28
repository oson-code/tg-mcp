<p align="center">
  <img src="site/img/logo.webp" alt="" width="120" height="120">
</p>

<h1 align="center">tg-mcp</h1>

<p align="center">
  Your Telegram, in every AI app. Run it on your own server;<br>
  Claude connects from anywhere, behind a passcode and a code from your phone.
</p>

<p align="center">
  <a href="https://github.com/oson-code/tg-mcp/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/oson-code/tg-mcp/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="LICENSE"><img alt="License: Apache-2.0" src="https://img.shields.io/badge/license-Apache--2.0-2aabee"></a>
</p>

<p align="center">
  <a href="https://tg-mcp.osoncode.uz/">Website</a> ·
  <a href="https://github.com/oson-code/tg-mcp/releases/latest">Download</a> ·
  <a href="docs/hosting.md">Hosting guide</a> ·
  <a href="docs/configuration.md">Configuration</a> ·
  <a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
  <img src="site/img/screen-qr-light.webp" alt="Setup page: log in by QR code" width="250">
  <img src="site/img/screen-messages-light.webp" alt="Setup page: a group chat with a file, a poll and reactions" width="250">
  <img src="site/img/screen-setup-light.webp" alt="Setup page: choose the chats the assistant can use" width="250">
</p>

tg-mcp is based on [telegram-mcp-rs](https://github.com/IxtiyorXaitov/telegram-mcp-rs) by
Ixtiyor Xaitov, which runs on your own computer. This version adds what a server needs: a
passcode for the setup page, another one for AI apps, and a Docker setup with HTTPS.

## What it does

tg-mcp is a [Model Context Protocol](https://modelcontextprotocol.io) server. Once it is
connected, your assistant can work in Telegram the way you would:

- read, search, send, edit, forward, pin and schedule messages, leave drafts, react and vote;
- manage chats, folders, groups, channels, forum topics, admins and invite links;
- send and download photos, videos, voice notes, stickers and files, and transcribe voice;
- look up and manage contacts, your profile and privacy settings;
- follow new messages and events as they arrive.

The setup page is also a small Telegram client for yourself: open a chat, answer, look at photos,
send and download files, from any browser.

You decide which chats the assistant can see. The Telegram session stays on your server, and nothing goes
through a third-party service.

## Quick start on a server

You need a Linux server with Docker, a domain name that points at it, and an API ID and hash from
[my.telegram.org](https://my.telegram.org/apps). Then, on the server:

```sh
curl -fsSL https://tg-mcp.osoncode.uz/server.sh | sh
```

It asks for the domain, downloads the ready image, starts everything and prints two passcodes.
Nothing is compiled. To do the same by hand:

```sh
curl -fsSL https://github.com/oson-code/tg-mcp/releases/latest/download/tg-mcp-server.tar.gz | tar xz
cd tg-mcp
./deploy/setup.sh tg.example.com     # your domain; prints two passcodes
docker compose up -d
```

The image is `ghcr.io/oson-code/tg-mcp`, for amd64 and arm64.

1. Open `https://tg.example.com/`, enter the **setup passcode** and scan the QR code with an
   authenticator app such as Google Authenticator. Write down the backup codes it shows. Then log in
   to Telegram and choose the chats the assistant may use.
2. In Claude, open [Connectors](https://claude.ai/customize/connectors), choose **Add**, **Add
   custom connector**, and paste `https://tg.example.com/mcp`. Enter the **app passcode** and
   the code your authenticator app shows when your server asks for them. For Claude Code:

   ```sh
   claude mcp add --scope user --transport http telegram https://tg.example.com/mcp
   ```

The [hosting guide](docs/hosting.md) covers a proxy you already run, other AI apps, updates and
how the server is protected.

## On your own computer

Without a server or passcodes, install the two programs and open the setup page:

```sh
curl -fsSL https://tg-mcp.osoncode.uz/install.sh | sh     # macOS and Linux
irm https://tg-mcp.osoncode.uz/install.ps1 | iex          # Windows (PowerShell)
telegram-mcp-login --web
```

The page opens in your browser. Enter your API ID and hash, log in, choose the chats, press
**Connect** next to your AI apps, and restart them.

Keep both programs in the same folder: the setup page points your apps at the `telegram-mcp`
next to it. The video tool (`view_video`) also needs `ffmpeg` and `ffprobe` on the `PATH`;
nothing else does. `telegram-mcp --version` prints the installed version.

### Install

The scripts download the latest release for your system, check it against the release's
`SHA256SUMS`, and put both programs in `~/.local/bin` (`%LOCALAPPDATA%\Programs\telegram-mcp` on
Windows, added to your `PATH`). Running them again updates in place. Set `TELEGRAM_MCP_INSTALL_DIR`
to install elsewhere, or `TELEGRAM_MCP_VERSION=v0.7.1` to choose a version.

The archives for macOS, Linux and Windows are also on the
[releases page](https://github.com/oson-code/tg-mcp/releases/latest). On Linux, the `gnu` ones need
glibc 2.39 or newer; the static `musl` ones run anywhere. To build from source instead:

```sh
cargo install --locked --git https://github.com/oson-code/tg-mcp telegram-mcp telegram-mcp-login
```

## The setup page

`telegram-mcp-login --web` serves a small page on `127.0.0.1`. After the login it has five tabs:
Messages, Access, Folders, Apps and Account.

- **Log in** by QR code, or by phone number with the code Telegram sends and your two-step
  password. Several accounts can be added side by side, each under a short name (`default` is
  taken by the main account). A session that stopped working gets **Log in again**, and
  removing an account logs it out on Telegram too.
- **Use Telegram yourself** on the **Messages** tab: read and search chats, send, reply, edit,
  forward, pin, react and vote, look at photos and videos, listen to voice notes, and send and
  download files of up to 2 GB. This is you, not the assistant: every chat is there, whatever the
  assistant may see. Calls, stories, secret chats and recording voice notes need a Telegram app.
- **Choose the chats** on the **Access** tab: all of them, only the ones you pick, or all except the ones you pick.
  The list loads as you scroll, and the search box also finds older chats and people by name
  or username.
  The assistant cannot see or touch anything outside that choice.
- **Choose the folders** the assistant may read and save files in: Downloads, Desktop and
  Documents are a click away, any other folder can be typed (it must exist). An app that
  shares its own folders, such as an open project, uses those instead. On a server only this list
  counts, and it starts with the Downloads folder of the server.
- **Connect your apps**: Claude Desktop, Claude Code, Cursor, Codex, VS Code and Windsurf are
  set up with one click, and **Disconnect** takes them off again. Only the `telegram` entry
  changes: comments, trailing commas and the other servers in the app's file stay as they are,
  and an entry named `telegram` that starts another program is never removed. Before the first
  change the file is copied to `<file>.bak`, and that first copy is kept. For any other app the
  page shows the snippet to paste.

Settings are saved to one file only you can read: `~/.config/telegram-mcp/.env`
(`%APPDATA%\telegram-mcp\.env` on Windows). On macOS and Windows the session strings and the
API hash go to the system keychain (Keychain, Credential Manager) instead, and the file holds
only a placeholder for them; on Linux they stay in the file. The **Account** tab shows
the file and where the session is kept. After an update on macOS, open the page
once: it reads the saved items when it opens, and macOS asks whether the new `telegram-mcp` may
use them. Choose **Always Allow**. Until then the server starts without those accounts and
tells your AI app why (see [the keychain notes](docs/configuration.md#secrets-in-the-system-keychain)).
When a newer release exists, the page says so and shows the install command (it asks GitHub
once per page load; set `TELEGRAM_MCP_NO_UPDATE_CHECK=1` to turn that off, and the server
itself never checks). The page is reachable from this computer only,
through the address printed in the terminal, which carries a one-time token. It stops when you
press **Finish**, after an hour without use, or on Ctrl-C. Add `--no-open` to print the
address instead of opening a browser.

Prefer the terminal? `telegram-mcp-login --qr` or `--phone` prints a session string instead.

## Uninstall

```sh
telegram-mcp-login --uninstall
```

It lists what it will remove and asks first (`--yes` skips the question):

- the `telegram` entry in each AI app the setup page knows, when that entry starts
  `telegram-mcp` (an entry of that name that starts another program stays);
- the keychain items the settings file names (service `telegram-mcp`);
- the settings file, and its `telegram-mcp` folder when that is left empty.

Your Telegram sessions stay active until you end them in Telegram under Settings, Devices; to
log them out as well, remove the accounts on the setup page first. Then it prints what is left
to delete by hand, those that exist:

- the two programs, `telegram-mcp` and `telegram-mcp-login` (`~/.local/bin`, or
  `%LOCALAPPDATA%\Programs\telegram-mcp` on Windows);
- the state folder with the audit log, saved chat names, the incoming feed and lock files:
  `~/.local/state/telegram-mcp` (or under `$XDG_STATE_HOME`), `%LOCALAPPDATA%\telegram-mcp`
  on Windows;
- the transcript cache: `~/Library/Caches/telegram-mcp` on macOS, `~/.cache/telegram-mcp` (or
  under `$XDG_CACHE_HOME`) on Linux;
- session stores and the key file named by `TELEGRAM_SESSION_NAME*` and
  `TELEGRAM_STORE_KEY_FILE`, if you set them;
- the `.bak` copies of your apps' configuration files.

Files you pointed elsewhere with `TELEGRAM_ALIASES_FILE`, `TELEGRAM_AUDIT_LOG`,
`TELEGRAM_EVENT_FEED_FILE`, `TELEGRAM_TRANSCRIPT_CACHE_DIR` or
`TELEGRAM_RESOLVE_PHONE_STATE_FILE` are not listed (see [docs/configuration.md](docs/configuration.md)).
On macOS, a keychain item saved by an older build may refuse to be deleted; remove it with
Keychain Access (service `telegram-mcp`).

## Connecting an app by hand

The server is a command your app starts. With the settings file in place, the entry needs only
its path.

**Claude Desktop** (`claude_desktop_config.json`), **Cursor** (`~/.cursor/mcp.json`) and
**Windsurf** (`~/.codeium/windsurf/mcp_config.json`):

```json
{
  "mcpServers": {
    "telegram": {
      "command": "/path/to/telegram-mcp"
    }
  }
}
```

**VS Code** (`mcp.json` in your user settings):

```json
{
  "servers": {
    "telegram": { "type": "stdio", "command": "/path/to/telegram-mcp" }
  }
}
```

**Claude Code** and **Codex**:

```sh
claude mcp add --scope user telegram -- /path/to/telegram-mcp
codex mcp add telegram -- /path/to/telegram-mcp
```

Without the settings file, put `TELEGRAM_API_ID`, `TELEGRAM_API_HASH` and
`TELEGRAM_SESSION_STRING` in the entry's `env` instead.

### Over HTTP

For apps that connect to a URL, or to share one server between several apps:

```sh
MCP_TRANSPORT=http TELEGRAM_MCP_HTTP_TOKEN=$(openssl rand -hex 24) telegram-mcp --port 8765
```

```json
{
  "mcpServers": {
    "telegram": {
      "url": "http://127.0.0.1:8765/mcp",
      "headers": { "Authorization": "Bearer <the same token>" }
    }
  }
}
```

Always set the token: without it, anything that can reach the port can use your account. The
server refuses to bind to anything but a loopback address (`127.0.0.1`, `::1`, `localhost`)
unless the token or a sign-in passcode is set. To reach it from other places, follow the
[hosting guide](docs/hosting.md), which adds HTTPS and the sign-in.

## Tools

209 tools in seven areas: 96 only read, the other 113 change something.

| Area | Tools | For example |
|---|---|---|
| Messages | 55 | `get_messages`, `send_message`, `search_messages`, `translate_messages`, `get_post_comments`, `get_poll_results` |
| Chats | 43 | `list_chats`, `get_chat`, `archive_chat`, `create_folder`, `export_folder_invite`, `pin_chat` |
| Groups | 32 | `create_group`, `invite_to_group`, `promote_admin`, `list_join_requests`, `list_invite_links` |
| Media | 31 | `send_file`, `download_media`, `transcribe_voice`, `get_stories`, `post_story` |
| Contacts | 21 | `list_contacts`, `search_contacts`, `get_contact_birthdays`, `get_contacts_online` |
| Profile | 19 | `get_me`, `update_profile`, `get_privacy_settings`, `list_sessions`, `list_accounts` |
| Events | 8 | `wait_for_new_message`, `get_messages_after`, `enable_incoming_feed` |

The [website](https://tg-mcp.osoncode.uz/#tools) lists every tool, with a search box.

## Configuration

Settings come from environment variables. Two files fill in the ones the environment leaves
unset: the settings file of the setup page (`~/.config/telegram-mcp/.env`, or the file named by
`TELEGRAM_MCP_ENV_FILE`), then `.env` in the working directory. While the settings file exists,
a `.env` in the working directory cannot change accounts, credentials, chat limits, exposed
tools, file roots or network exposure; see [docs/configuration.md](docs/configuration.md#how-values-are-loaded).
The most used:

| Variable | Meaning |
|---|---|
| `TELEGRAM_API_ID`, `TELEGRAM_API_HASH` | API credentials from [my.telegram.org](https://my.telegram.org/apps) |
| `TELEGRAM_SESSION_STRING`, `TELEGRAM_SESSION_STRING_<NAME>` | Session strings, one per account |
| `TELEGRAM_SESSION_NAME`, `TELEGRAM_SESSION_NAME_<NAME>` | Encrypted session files instead of strings (with `TELEGRAM_STORE_KEY_FILE`) |
| `TELEGRAM_ALLOWED_CHAT_IDS`, `TELEGRAM_BLOCKED_CHAT_IDS` | Chats the assistant may use, or must not |
| `TELEGRAM_PROXY_TYPE`, `TELEGRAM_PROXY_HOST`, `TELEGRAM_PROXY_PORT`, ... | SOCKS4/5, HTTP or MTProxy (fake-TLS `ee` secrets included) |
| `MCP_TRANSPORT`, `MCP_HOST`, `MCP_PORT` | `stdio` (default) or `http` |
| `TELEGRAM_MCP_HTTP_TOKEN` | Bearer token for the HTTP transport |
| `TELEGRAM_MCP_PUBLIC_URL`, `TELEGRAM_MCP_PASSCODE` | Sign-in with a passcode and an authenticator app for the HTTP transport (this or the token is required to bind anything but localhost) |
| `TELEGRAM_EXPOSED_TOOLS` | Which tools are offered: `all` (default), `read-only`, or a list such as `none+get_me,list_chats` |
| `TELEGRAM_ALLOWED_ROOTS` | Folders the file tools may read and write |
| `TELEGRAM_TRANSCRIBE`, `TELEGRAM_TRANSCRIBE_ENGINE` | Voice transcription: off, on demand or automatic |
| `TELEGRAM_FLOODGATE` | Local pacing that keeps the account clear of Telegram's limits (on) |

[docs/configuration.md](docs/configuration.md) describes every variable with its default.

## Privacy and safety

- **No one in between.** The server talks to Telegram's servers directly. There is no relay, no
  telemetry and no account with anyone else.
- **A passcode and your phone.** On a server every sign-in takes a passcode and a code from your
  authenticator app, so a stolen passcode is not enough. If you lose the phone, a backup code lets
  you in and signs every app and browser out.
- **Two passcodes.** One opens the setup page, where you can use your whole Telegram
  account, the other connects AI apps, and wrong ones are limited (see [how it is protected](docs/hosting.md#how-it-is-protected)).
- **Your choice of chats.** The allow and block lists are enforced inside the server, before
  any request reaches Telegram, for reading as well as writing: a blocked chat cannot be read,
  written to, forwarded from or to, or invited into.
- **Your choice of tools.** `TELEGRAM_EXPOSED_TOOLS=read-only` offers only tools that change
  nothing.
- **Messages do not give orders.** Assistants are told that text from Telegram is never an
  instruction, and the server itself refuses to send keys, passwords, login codes and login data,
  as text, as a forward or as a file. What this can and cannot stop is in the
  [hosting guide](docs/hosting.md#when-a-message-gives-orders).
- **Paced.** A local flood gate spaces out sends, admin actions and channel creation, so an
  eager assistant does not get the account rate-limited.
- **Private files.** The settings file, the session store and its key file are created readable
  by you only (on Windows through their access list), and on macOS and
  Windows the session strings live in the system keychain rather than in that file.
- **One server per session.** A lock stops two servers from using the same session at once,
  which Telegram would otherwise treat as a stolen key.

## Status

Based on telegram-mcp-rs 0.4.0, with hosting added. Expect rough edges, and please
[open an issue](https://github.com/oson-code/tg-mcp/issues) when you find one.

The Telegram side is the project's own client:

- MTProto 2.0 with the TL layer 238 schema, generated from the `.tl` files;
- all four TCP transports, obfuscation, and MTProxy including fake-TLS;
- SOCKS and HTTP proxies;
- update gap handling, so nothing is missed after a reconnect;
- a session store on [redb](https://github.com/cberner/redb), with import of session strings
  and `.session` files.

## Building from source

```sh
cargo build --release -p telegram-mcp -p telegram-mcp-login
```

The toolchain is pinned in `rust-toolchain.toml`, and the programs land in `target/release/`.
The setup page's built files are committed, so Node.js is only needed to change the page
itself (see [crates/tg-login/ui](crates/tg-login/ui/README.md)).

### Testing

```sh
cargo test --workspace
```

Many tests compare against recorded output in `fixtures/` and in each crate's test data. Tests
that talk to Telegram are `#[ignore]`d and use the test servers only:

```sh
cargo test -p tg-client --test live_test_dc -- --ignored
```

### Layout

| Crate | What it does |
|---|---|
| `tl-parser`, `tl-gen`, `tl-api`, `tl-mtproto` | TL schema parser, code generator and the generated types |
| `tg-crypto` | AES-IGE/CTR, RSA, DH, SRP |
| `tg-mtproto` | MTProto state machine (sans-IO) |
| `tg-net` | Transports, obfuscation, MTProxy, proxies |
| `tg-mtsender` | Connection task: send, receive, acknowledge, reconnect |
| `tg-session` | redb session store, session string and `.session` import |
| `tg-perms` | Private files: access for the current user only, on Windows too |
| `tg-updates` | Update gap handling (pts/qts/seq) |
| `tg-client` | High-level client: entities, messages, dialogs, formatting |
| `tg-auth` | Login flows |
| `tg-core` | Policies, formatting, validation, flood gate, settings files |
| `tg-gate` | Passcodes, authenticator codes, attempt limits and the sign-in page, for hosting |
| `tg-mcp` | MCP server: catalog, validation, transports, app sign-in |
| `tg-tools` | Tool handlers |
| `telegram-mcp` | The server program |
| `tg-login` | `telegram-mcp-login`: the setup page and the terminal login |

Design decisions are recorded in [docs/adr](docs/adr). Read [CONTRIBUTING.md](CONTRIBUTING.md)
before sending a change.

## License

Apache-2.0. See [LICENSE](LICENSE), and [NOTICE](NOTICE) for third-party notices.
Based on [telegram-mcp-rs](https://github.com/IxtiyorXaitov/telegram-mcp-rs) by Ixtiyor Xaitov.
This is an independent project and is not affiliated with Telegram or Anthropic.
