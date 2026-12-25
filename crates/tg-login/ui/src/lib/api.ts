// Talks to the setup server. Every call carries the token from the page address; the token
// is moved out of the address bar at start so it does not linger in history or screenshots.

const KEY = 'telegram-mcp-setup-token';

function takeToken(): string {
  const fromHash = location.hash.replace(/^#/, '');
  if (fromHash) {
    sessionStorage.setItem(KEY, fromHash);
    history.replaceState(null, '', location.pathname + location.search);
    return fromHash;
  }
  return sessionStorage.getItem(KEY) ?? '';
}

const token = takeToken();

// Set once the server says the page runs on a server (telegram-mcp-login --serve). There a
// session cookie opens the page instead of the token.
let onServer = false;

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
  ) {
    super(message);
  }
}

async function call<T>(method: 'GET' | 'POST', path: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(`/api${path}`, {
      method,
      headers: {
        'x-setup-token': token,
        ...(body === undefined ? {} : { 'content-type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new ApiError(
      onServer
        ? 'The server did not answer. Check your connection and try again.'
        : 'The setup server stopped. Run telegram-mcp-login --web again.',
      0,
    );
  }
  const text = await res.text();
  const data: unknown = text ? JSON.parse(text) : null;
  if (!res.ok) {
    // The session on the server ended: its first page asks for the passcode again.
    if (data && typeof data === 'object' && 'signed_out' in data) location.replace('/');
    const message =
      data && typeof data === 'object' && 'error' in data && typeof data.error === 'string'
        ? data.error
        : `The request failed (${res.status}).`;
    throw new ApiError(message, res.status);
  }
  return data as T;
}

export const get = <T>(path: string) => call<T>('GET', path);
export const post = <T>(path: string, body: unknown = {}) => call<T>('POST', path, body);
export const hasToken = token !== '';

/** Sends a file to the server, which passes it on to Telegram. Answers with its id. */
export function upload(
  file: File,
  label: string,
  onprogress: (part: number) => void,
  signal: AbortSignal,
): Promise<string> {
  return new Promise((resolve, reject) => {
    // fetch() does not tell how much of a body was sent.
    const request = new XMLHttpRequest();
    const query = new URLSearchParams({ label, name: file.name, mime: file.type });
    request.open('POST', `/api/tg/upload?${query}`);
    request.setRequestHeader('x-setup-token', token);
    request.setRequestHeader('content-type', 'application/octet-stream');
    request.upload.onprogress = (e) => e.lengthComputable && onprogress(e.loaded / e.total);
    request.onerror = () => reject(new ApiError('The upload was interrupted. Try again.', 0));
    request.onabort = () => reject(new ApiError('The upload was cancelled.', 0));
    request.onload = () => {
      let data: { id?: string; error?: string; signed_out?: boolean } = {};
      try {
        data = JSON.parse(request.responseText) as typeof data;
      } catch {
        // A proxy in front of the server answered.
      }
      if (data.signed_out) location.replace('/');
      if (request.status === 200 && data.id) resolve(data.id);
      else if (request.status === 413 && !data.error)
        reject(new ApiError('The web server in front of this page refuses files this large.', 413));
      else reject(new ApiError(data.error ?? `The upload failed (${request.status}).`, request.status));
    };
    signal.addEventListener('abort', () => request.abort(), { once: true });
    request.send(file);
  });
}

export async function loadState(): Promise<State> {
  const state = await get<State>('/state');
  onServer = state.hosted !== null;
  return state;
}

// Shapes of the server's answers.

export interface Account {
  label: string;
  name: string;
  username: string | null;
  phone: string | null;
  id: number;
}

export type Step =
  | { step: 'connecting' }
  | { step: 'qr'; size: number; modules: string; expires: number }
  | { step: 'phone' }
  | { step: 'code'; phone: string; delivery: 'app' | 'sms' | 'call' | 'email' | 'other' }
  | { step: 'password'; hint: string | null }
  | { step: 'done'; account: Account }
  | { step: 'failed'; message: string };

export type AccessMode = 'all' | 'allow' | 'block';

export interface Access {
  mode: AccessMode;
  chats: (number | string)[];
}

export interface State {
  version: string;
  settings_file: string | null;
  secrets: 'keychain' | 'file';
  test_dc: boolean;
  credentials: { api_id: number; from: 'page' | 'saved' | 'app' } | null;
  accounts: { label: string }[];
  access: Access;
  // Folders the assistant may read and save files in, as saved.
  folders: string[];
  // Common folders that exist on this computer.
  folder_suggestions: { name: string; path: string }[];
  login: Step | null;
  server: { path: string; found: boolean };
  // The first read of the saved secrets from the system keychain.
  keychain_read: KeychainRead;
  os: string;
  // Set when the page runs on a server: the address AI apps connect to.
  hosted: { mcp_url: string } | null;
}

export interface KeychainRead {
  state: 'reading' | 'done' | 'failed';
  error: string | null;
}

export interface Chat {
  id: number;
  title: string;
  kind: 'user' | 'bot' | 'group' | 'channel' | 'saved';
  username: string | null;
}

export interface Client {
  id: string;
  name: string;
  detected: boolean;
  connected: boolean;
  // The entry starts telegram-mcp; another program's entry is never removed.
  ours: boolean;
  location: string;
}

export interface CountryCode {
  code: string;
  prefixes: string[];
  patterns: string[];
}

export interface Country {
  iso2: string;
  name: string;
  codes: CountryCode[];
}
