// Shapes and helpers of the Messages tab.

import { post } from './api';

export interface Person {
  id: number;
  name: string;
  photo: string | null;
}

export interface Preview {
  id: number;
  date: number;
  out: boolean;
  from: string | null;
  text: string;
}

export interface Status {
  online?: boolean;
  until?: number;
  seen?: number;
  text?: string;
}

/** A chat; the fields after `delete` are there when it is a line of the chat list. */
export interface Dialog {
  id: number;
  // Goes back to the server with every request: a new connection finds the chat with it.
  hash: string | null;
  title: string;
  kind: 'user' | 'bot' | 'group' | 'channel' | 'saved';
  username: string | null;
  photo: string | null;
  members: number | null;
  status: Status | null;
  verified: boolean;
  forum: boolean;
  left: boolean;
  join: boolean;
  // Saving and forwarding are turned off in this chat.
  protected: boolean;
  // Login codes arrive here; a server does not show them.
  locked: boolean;
  send: boolean;
  media: boolean;
  pin: boolean;
  delete: boolean;
  pinned?: boolean;
  archived?: boolean;
  muted?: boolean;
  unread?: number;
  marked?: boolean;
  mentions?: number;
  read_in?: number;
  read_out?: number;
  top?: number;
  last?: Preview | null;
}

export interface Entity {
  type: string;
  offset: number;
  length: number;
  url?: string;
  user?: number;
}

export interface Picture {
  src: string;
  full: string;
  w: number;
  h: number;
  size: number;
  name: string;
}

export interface PollAnswer {
  text: string;
  option: string;
  voters: number | null;
  chosen: boolean;
  correct: boolean;
}

export type FileKind = 'gif' | 'video' | 'round' | 'voice' | 'audio' | 'sticker' | 'file';

export interface FileMedia {
  kind: FileKind;
  name: string;
  mime: string;
  size: number;
  src: string;
  thumb?: string;
  w?: number;
  h?: number;
  duration?: number;
  title?: string;
  performer?: string;
  alt?: string;
  spoiler?: boolean;
}

export type Media =
  | (Picture & { kind: 'photo'; spoiler: boolean })
  | FileMedia
  | {
      kind: 'page';
      url: string;
      site: string | null;
      title: string | null;
      text: string | null;
      photo: Picture | null;
    }
  | { kind: 'place'; title: string; address: string; lat: number; long: number }
  | { kind: 'contact'; name: string; phone: string }
  | { kind: 'dice'; emoji: string; value: number }
  | {
      kind: 'poll';
      question: string;
      answers: PollAnswer[];
      total: number | null;
      closed: boolean;
      multiple: boolean;
      quiz: boolean;
      public: boolean;
    }
  | { kind: 'list'; title: string; items: { text: string; done: boolean }[] }
  | { kind: 'other'; text: string };

export interface BotButton {
  text: string;
  url?: string;
  data?: string;
  copy?: string;
  app?: boolean;
}

export interface Message {
  id: number;
  date: number;
  out: boolean;
  service?: string;
  from?: Person;
  text?: string;
  entities?: Entity[];
  reply?: { id: number | null; text: string | null; name?: string | null };
  forwarded?: string;
  via?: string;
  media?: Media;
  group?: string;
  edited?: boolean;
  // What goes into the editor when that is not simply the text.
  edit?: { text: string; plain?: boolean; loses?: boolean };
  pinned?: boolean;
  protected?: boolean;
  mentioned?: boolean;
  views?: number;
  author?: string;
  reactions?: { emoji: string | null; count: number; mine: boolean }[];
  buttons?: BotButton[][];
  keyboard?: string[][];
}

export interface Hit {
  chat: Dialog;
  id: number;
  date: number;
  from: string | null;
  text: string;
}

export interface Info {
  chat: Dialog | null;
  about: string | null;
  phone?: string | null;
  blocked?: boolean;
  common?: number;
  members?: number | null;
  online?: number | null;
  people?: Person[];
}

/** One request about a chat. */
export function ask<T>(
  label: string,
  chat: Pick<Dialog, 'id' | 'hash'>,
  what: string,
  body: Record<string, unknown> = {},
): Promise<T> {
  return post<T>(`/tg/${what}`, { label, chat: chat.id, hash: chat.hash, ...body });
}

export const isFile = (m: Media | undefined): m is FileMedia =>
  !!m && 'src' in m && m.kind !== 'photo';

/** What the viewer opens: pictures and videos. */
export const isVisual = (m: Media | undefined): boolean =>
  m?.kind === 'photo' || m?.kind === 'video' || m?.kind === 'gif' || m?.kind === 'round';

/** The address that saves a file instead of showing it. */
export const downloadLink = (src: string) => `${src}?download=1`;

export const chatTitle = (c: Pick<Dialog, 'kind' | 'title'>) =>
  c.kind === 'saved' ? 'Saved Messages' : c.title;

// ---------------------------------------------------------------------------------------------
// Text

/** A web address that may be opened; `null` for anything a link must not start. */
export function safeUrl(raw: string): string | null {
  const text = /^[a-z][a-z0-9+.-]*:/i.test(raw) ? raw : `https://${raw}`;
  try {
    const url = new URL(text);
    return ['http:', 'https:', 'mailto:', 'tel:', 'tg:'].includes(url.protocol) ? url.href : null;
  } catch {
    return null;
  }
}

/** The username of a link to a public chat, such as https://t.me/name or t.me/name/12. */
export function chatOfLink(url: string): { name: string; id: number | null } | null {
  const m = /^https?:\/\/(?:www\.)?(?:t|telegram)\.me\/([a-z][a-z0-9_]{3,31})(?:\/(\d+))?\/?$/i.exec(
    url,
  );
  return m?.[1] ? { name: m[1], id: m[2] ? Number(m[2]) : null } : null;
}

export interface Node {
  type: string;
  text: string;
  entity: Entity | null;
  children: Node[];
}

/** Text with its formatting as a tree. Entities that overlap are cut at their parent's end. */
export function richText(text: string, entities: Entity[] = []): Node[] {
  const sorted = [...entities]
    .filter((e) => e.length > 0 && e.offset < text.length)
    .sort((a, b) => a.offset - b.offset || b.length - a.length);
  let next = 0;
  const plain = (from: number, to: number): Node[] =>
    to > from ? [{ type: 'text', text: text.slice(from, to), entity: null, children: [] }] : [];
  const build = (from: number, to: number): Node[] => {
    const nodes: Node[] = [];
    let at = from;
    while (next < sorted.length) {
      const e = sorted[next];
      if (!e || e.offset >= to) break;
      next += 1;
      const start = Math.max(e.offset, at);
      const end = Math.min(e.offset + e.length, to);
      if (end <= start) continue;
      nodes.push(...plain(at, start));
      nodes.push({
        type: e.type,
        text: text.slice(start, end),
        entity: e,
        children: build(start, end),
      });
      at = end;
    }
    nodes.push(...plain(at, to));
    return nodes;
  };
  return build(0, text.length);
}

/** One to three emoji and nothing else, which are shown large. */
export const isBigEmoji = (text: string) =>
  /^(?:\p{Extended_Pictographic}(?:\p{Emoji_Modifier}|\uFE0F|\u200D\p{Extended_Pictographic})*\s*){1,3}$/u.test(
    text,
  );

// ---------------------------------------------------------------------------------------------
// Numbers and times

const clock = new Intl.DateTimeFormat(undefined, { timeStyle: 'short' });
const weekday = new Intl.DateTimeFormat(undefined, { weekday: 'short' });
const shortDay = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' });
const longDay = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'long' });
const oldDay = new Intl.DateTimeFormat(undefined, {
  day: 'numeric',
  month: 'long',
  year: 'numeric',
});
const numericDay = new Intl.DateTimeFormat(undefined, { dateStyle: 'short' });
const exact = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'medium' });

const at = (seconds: number) => new Date(seconds * 1000);
const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
const daysAgo = (d: Date) => Math.round((midnight(new Date()) - midnight(d)) / 86_400_000);

export const timeText = (seconds: number) => clock.format(at(seconds));
export const exactTime = (seconds: number) => exact.format(at(seconds));
export const dayOf = (seconds: number) => midnight(at(seconds));

/** The time in a line of the chat list. */
export function listTime(seconds: number): string {
  const d = at(seconds);
  const days = daysAgo(d);
  if (days <= 0) return clock.format(d);
  if (days < 7) return weekday.format(d);
  return d.getFullYear() === new Date().getFullYear() ? shortDay.format(d) : numericDay.format(d);
}

/** The heading between two days of a chat. */
export function dayText(seconds: number): string {
  const d = at(seconds);
  const days = daysAgo(d);
  if (days === 0) return 'Today';
  if (days === 1) return 'Yesterday';
  return (d.getFullYear() === new Date().getFullYear() ? longDay : oldDay).format(d);
}

export function sizeText(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ['KB', 'MB', 'GB'];
  let size = bytes / 1024;
  let unit = 0;
  while (size >= 1000 && unit < units.length - 1) {
    size /= 1024;
    unit += 1;
  }
  return `${size < 10 ? size.toFixed(1) : Math.round(size)} ${units[unit]}`;
}

export function durationText(seconds: number): string {
  const s = Math.max(0, Math.round(seconds));
  const rest = String(s % 60).padStart(2, '0');
  const minutes = Math.floor(s / 60);
  if (minutes < 60) return `${minutes}:${rest}`;
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}:${rest}`;
}

export function countText(n: number): string {
  if (n < 1000) return String(n);
  if (n < 1_000_000) return `${(n / 1000).toFixed(n < 10_000 ? 1 : 0).replace('.0', '')}K`;
  return `${(n / 1_000_000).toFixed(1).replace('.0', '')}M`;
}

/** The line under the name of a chat. */
export function statusText(chat: Dialog, online?: number | null): string {
  if (chat.kind === 'saved') return 'your own cloud chat';
  if (chat.kind === 'bot') return 'bot';
  if (chat.kind === 'user') {
    const s = chat.status;
    if (!s) return chat.locked ? 'service messages' : 'last seen a long time ago';
    if (s.online && (s.until ?? 0) * 1000 > Date.now()) return 'online';
    const seen = s.seen ?? s.until;
    if (seen) {
      const minutes = Math.floor((Date.now() / 1000 - seen) / 60);
      if (minutes < 1) return 'last seen just now';
      if (minutes < 60) return `last seen ${minutes} min ago`;
      const days = daysAgo(at(seen));
      if (days === 0) return `last seen at ${timeText(seen)}`;
      if (days === 1) return `last seen yesterday at ${timeText(seen)}`;
      return `last seen ${listTime(seen)}`;
    }
    return s.text ?? '';
  }
  const word = chat.kind === 'channel' ? 'subscriber' : 'member';
  if (!chat.members) return chat.kind;
  const count = `${chat.members.toLocaleString()} ${word}${chat.members === 1 ? '' : 's'}`;
  return online && online > 1 ? `${count}, ${online.toLocaleString()} online` : count;
}

export const isOnline = (chat: Dialog) =>
  !!chat.status?.online && (chat.status.until ?? 0) * 1000 > Date.now();

// ---------------------------------------------------------------------------------------------
// Lists of messages

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/**
 * Puts loaded messages into a list that is sorted by id. A loaded page has every message between
 * its oldest and its newest, so what the list has there and the page does not was deleted.
 * `newest` says that nothing follows the page. Messages that did not change keep their object.
 */
export function mergeMessages(list: Message[], page: Message[], newest: boolean): Message[] {
  if (!page.length) return newest ? [] : list;
  const ids = page.map((m) => m.id);
  const from = Math.min(...ids);
  const to = newest ? Infinity : Math.max(...ids);
  const old = new Map(list.map((m) => [m.id, m]));
  const fresh = page.map((m) => {
    const before = old.get(m.id);
    return before && same(before, m) ? before : m;
  });
  const merged = [...list.filter((m) => m.id < from || m.id > to), ...fresh];
  merged.sort((a, b) => a.id - b.id);
  return merged.length === list.length && merged.every((m, i) => m === list[i]) ? list : merged;
}

/** The first page of the chat list, loaded again, on top of the rest that was loaded before. */
export function mergeDialogs(list: Dialog[], first: Dialog[]): Dialog[] {
  const old = new Map(list.map((c) => [c.id, c]));
  const fresh = first.map((c) => {
    const before = old.get(c.id);
    return before && same(before, c) ? before : c;
  });
  const ids = new Set(first.map((c) => c.id));
  const merged = [...fresh, ...list.filter((c) => !ids.has(c.id))];
  return merged.length === list.length && merged.every((c, i) => c === list[i]) ? list : merged;
}
