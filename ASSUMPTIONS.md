# Assumptions

Guesses made while building this project that still need a real answer. Each ID matches a
`TODO(assumption A-NNN)` block in the code. Managed per the `assumption-todos` skill.

## Open

### A-001 — the server has a hostname of its own
- **Where:** `.env.example` (`DOMAIN`)
- **Assumed:** tg-mcp.osoncode.uz is the public landing page, so the server uses another name.
- **Question:** Which hostname should the MCP server and its setup page use?
- **Key points:**
  - One name cannot point at GitHub Pages and at the server at the same time.
  - Only DOMAIN changes, and its DNS record.
  - Who can answer: the project owner.
- **Raised:** 2026-12-25

### A-002 — a passcode has at least 12 characters
- **Where:** `crates/tg-gate/src/passcode.rs` (`MIN_CHARS`, test), `.env.example`
- **Assumed:** 12 characters are the shortest passcode worth accepting on a public address.
- **Question:** Is a 12-character minimum acceptable, or do you want short PIN-style passcodes?
- **Key points:**
  - Shorter ones are quicker to type but rely on the attempt limits alone.
  - Only MIN_CHARS changes, with the .env.example and docs/configuration.md text.
  - Who can answer: the project owner.
- **Raised:** 2026-12-25

### A-003 — an app that is not used for 30 days must sign in again
- **Where:** `crates/tg-mcp/src/settings.rs` (`DEFAULT_SIGN_IN_DAYS`, test), `.env.example`
- **Assumed:** 30 unused days are a fair balance between convenience and a forgotten device.
- **Question:** After how many unused days should a connected app need the passcode again?
- **Key points:**
  - Longer keeps lost devices connected; shorter asks for the passcode more often.
  - TELEGRAM_MCP_SIGN_IN_DAYS changes it without a new build; only the default is a guess.
  - Who can answer: the project owner.
- **Raised:** 2026-12-25

### A-004 — the hosted setup page stays open for 12 hours
- **Where:** `crates/tg-login/src/web/hosted.rs` (`SESSION_LIFE`), `docs/hosting.md`
- **Assumed:** a browser may use the setup page for 12 hours before the passcode is asked again.
- **Question:** How long should the setup page stay open in a browser after the passcode?
- **Key points:**
  - Longer leaves Telegram logins and chat limits open on an unattended computer.
  - Only SESSION_LIFE changes, with the docs/hosting.md text.
  - Who can answer: the project owner.
- **Raised:** 2026-12-25

### A-005 — apps on a hosted server cannot read Telegram's login codes
- **Where:** `crates/tg-tools/src/app.rs` (`LOGIN_CODES`, test),
  `crates/tg-login/src/web/messenger/mod.rs` (`LOGIN_CODES`), `docs/hosting.md`
- **Assumed:** nobody needs the chat "Telegram" (777000), where login codes arrive, on a server.
- **Question:** Should apps, or the Messages tab, show Telegram's service chat on a hosted server?
- **Key points:**
  - Whoever reads a code can log in elsewhere, and no passcode change ends that login.
  - Only this block, `hides` of the Messages tab and docs/hosting.md change. Local use is not
    affected.
  - Who can answer: the project owner.
- **Raised:** 2026-12-25

### A-006 — what counts as a secret in outgoing messages
- **Where:** `crates/tg-core/src/outgoing.rs` (`SecretGuard`)
- **Assumed:** keys, tokens, login sessions, login codes, links with a password, and lines such as
  "password: Abc123". Card numbers, phone numbers and addresses are not blocked.
- **Question:** Which other things must an assistant never send, card numbers for example?
- **Key points:**
  - Something missing here is held back only by the assistant's own judgement.
  - Something too common here blocks messages the owner asked for; they stay as drafts.
  - Only this module changes. Who can answer: the project owner.
- **Raised:** 2026-12-25

## Resolved

### A-007 — a lost phone is replaced from the server's terminal, without backup codes
- **Where:** `crates/tg-login/src/authenticator.rs` (`set_up`)
- **Assumed:** whoever runs the server can open a terminal there, so no backup codes are given out.
- **Question:** Do you also want one-time backup codes for getting in without your phone?
- **Answer:** yes, per the project owner. A used backup code, a replaced phone and a restored backup
  also sign every app and browser out; the server stays logged in to Telegram.
- **Resolved:** 2026-12-28 — `crates/tg-gate/src/backup.rs` and `sign_ins.rs` added.
