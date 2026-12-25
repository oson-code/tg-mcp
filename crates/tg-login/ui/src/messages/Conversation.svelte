<script lang="ts" module>
  // Messages without an answer from Telegram yet: account, chat and text, with their numbers.
  const unsent = new Map<string, number>();
</script>

<script lang="ts">
  import { onMount, tick } from 'svelte';
  import ArrowDown from '@lucide/svelte/icons/arrow-down';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import Copy from '@lucide/svelte/icons/copy';
  import Download from '@lucide/svelte/icons/download';
  import Ellipsis from '@lucide/svelte/icons/ellipsis-vertical';
  import Forward from '@lucide/svelte/icons/forward';
  import Info from '@lucide/svelte/icons/info';
  import ListChecks from '@lucide/svelte/icons/list-checks';
  import Lock from '@lucide/svelte/icons/lock';
  import Pencil from '@lucide/svelte/icons/pencil';
  import Pin from '@lucide/svelte/icons/pin';
  import PinOff from '@lucide/svelte/icons/pin-off';
  import Reply from '@lucide/svelte/icons/reply';
  import Search from '@lucide/svelte/icons/search';
  import Trash from '@lucide/svelte/icons/trash';
  import X from '@lucide/svelte/icons/x';
  import Button from '../components/Button.svelte';
  import RadioMark from '../components/Check.svelte';
  import ListItem from '../components/ListItem.svelte';
  import Menu, { menuAt, type MenuAt, type MenuItem } from '../components/Menu.svelte';
  import Modal from '../components/Modal.svelte';
  import Spinner from '../components/Spinner.svelte';
  import { toast } from '../components/Toast.svelte';
  import { repeat } from '../lib/repeat';
  import {
    ask,
    chatTitle,
    dayOf,
    dayText,
    downloadLink,
    isFile,
    isVisual,
    listTime,
    mergeMessages,
    safeUrl,
    statusText,
    type Dialog,
    type Message,
  } from '../lib/telegram';
  import { REACTIONS, type Actions } from './actions';
  import Bubble from './Bubble.svelte';
  import ChatIcon from './ChatIcon.svelte';
  import ChatInfo from './ChatInfo.svelte';
  import Composer, { keepDraft } from './Composer.svelte';
  import { choose, type Chosen } from './files';
  import ForwardTo from './ForwardTo.svelte';
  import SendFiles from './SendFiles.svelte';
  import Viewer from './Viewer.svelte';

  interface Props {
    label: string;
    chat: Dialog;
    // Chats a message can be forwarded to.
    chats: Dialog[];
    // The message to start at, instead of the newest.
    start: number | null;
    onback: () => void;
    onchange: (chat: Dialog) => void;
    onopen: (who: string | number, message?: number) => void;
    onopenchat: (chat: Dialog) => void;
    onmenu: (chat: Dialog, event: MouseEvent) => void;
    onjoin: () => Promise<void>;
  }

  let { label, chat, chats, start, onback, onchange, onopen, onopenchat, onmenu, onjoin }: Props =
    $props();

  type Page = { messages: Message[]; more: boolean };

  let messages = $state.raw<Message[]>([]);
  let loading = $state(true);
  let failure = $state('');
  // Older messages exist, and the newest one is loaded.
  let older = $state(false);
  let atEnd = $state(true);
  let busyOlder = false;
  let busyNewer = false;
  let scroller = $state<HTMLDivElement>();
  let composer = $state<Composer>();
  let nearBottom = $state(true);
  // Where the unread messages started when the chat was opened.
  let unreadAfter = $state<number | null>(null);
  let pending = $state<{ key: number; text: string }[]>([]);
  let nextPending = 0;

  let reply = $state.raw<Message | null>(null);
  let editing = $state.raw<Message | null>(null);
  let menu = $state.raw<{ message: Message; at: MenuAt } | null>(null);
  let highlighted = $state<number | null>(null);
  let selecting = $state(false);
  let selected = $state.raw<number[]>([]);
  let deleting = $state.raw<number[] | null>(null);
  let everyone = $state(true);
  let forwarding = $state.raw<number[] | null>(null);
  let busy = $state(false);
  let chosen = $state<Chosen[] | null>(null);
  let caption = $state('');
  let viewing = $state<number | null>(null);
  let showInfo = $state(false);
  let dropping = $state(false);
  let pinned = $state.raw<Message[]>([]);
  let pinnedAt = $state(0);
  let searching = $state(false);
  let query = $state('');
  let hits = $state.raw<Message[] | null>(null);
  let answer = $state('');

  const newest = $derived(messages[messages.length - 1]?.id ?? 0);
  const visuals = $derived(messages.filter((m) => isVisual(m.media)));
  const person = $derived(chat.kind === 'user' || chat.kind === 'bot');
  const keyboard = $derived.by(() => {
    if (chat.kind !== 'bot') return null;
    const last = messages.findLast((m) => m.keyboard || m.out);
    return last?.keyboard ?? messages.findLast((m) => m.keyboard)?.keyboard ?? null;
  });

  type Row =
    | { kind: 'unread'; key: string }
    | { kind: 'service'; key: string; message: Message }
    | { kind: 'messages'; key: string; messages: Message[]; first: boolean; last: boolean };

  const TOGETHER = 600;
  const days = $derived.by(() => {
    const all: { day: number; text: string; rows: Row[] }[] = [];
    let rows: Row[] = [];
    let day = 0;
    let marked = false;
    let before = null as Extract<Row, { kind: 'messages' }> | null;
    for (const m of messages) {
      if (dayOf(m.date) !== day) {
        day = dayOf(m.date);
        rows = [];
        all.push({ day, text: dayText(m.date), rows });
        before = null;
      }
      if (!marked && unreadAfter !== null && m.id > unreadAfter && !m.out) {
        marked = true;
        rows.push({ kind: 'unread', key: 'unread' });
        before = null;
      }
      if (m.service !== undefined) {
        rows.push({ kind: 'service', key: `m${m.id}`, message: m });
        before = null;
        continue;
      }
      const last = before?.messages[before.messages.length - 1];
      if (before && last && m.group && last.group === m.group) {
        before.messages.push(m);
        continue;
      }
      const joined =
        !!last && last.out === m.out && last.from?.id === m.from?.id && m.date - last.date < TOGETHER;
      if (before && joined) before.last = false;
      before = { kind: 'messages', key: `m${m.id}`, messages: [m], first: !joined, last: true };
      rows.push(before);
    }
    return all;
  });

  // ---------------------------------------------------------------------------------------------
  // Loading

  const history = (way: string, id: number) => ask<Page>(label, chat, 'history', { way, id });
  const away = () =>
    scroller ? scroller.scrollHeight - scroller.scrollTop - scroller.clientHeight : 0;

  // At the very end, where the chat stays when the pinned message, a longer draft or the keyboard
  // of a phone takes some of its height. Only scrolling up leaves it: on the way down there, the
  // end is not reached yet.
  let atBottom = false;
  let lastTop = 0;
  function holdBottom(element: HTMLElement) {
    const watch = new ResizeObserver(() => {
      if (atBottom) element.scrollTop = element.scrollHeight;
    });
    watch.observe(element);
    return () => watch.disconnect();
  }

  async function toBottom(smooth = false) {
    await tick();
    atBottom = true;
    scroller?.scrollTo({ top: scroller.scrollHeight, behavior: smooth ? 'smooth' : 'auto' });
  }

  /** Scrolls until `row` is this far down the chat; 1 is the bottom. */
  function place(row: Element, part: number) {
    if (!scroller) return;
    atBottom = false;
    const { top, height } = scroller.getBoundingClientRect();
    const box = row.getBoundingClientRect();
    scroller.scrollTop += box.top - top - Math.max(48, (height - box.height) * part);
  }

  /** Shows the newest messages, or the ones around `id`. */
  async function show(id: number | null) {
    failure = '';
    try {
      const page = await history('around', id ?? 0);
      messages = mergeMessages([], page.messages, false);
      older = page.messages.length > 0;
      atEnd = id === null || newest >= (chat.top ?? 0);
      loading = false;
      return true;
    } catch (err) {
      loading = false;
      failure = (err as Error).message;
      return false;
    }
  }

  async function open() {
    loading = true;
    const unread = (chat.unread ?? 0) > 0 && (chat.read_in ?? 0) > 0;
    if (start !== null) {
      if (await show(start)) await mark(start);
      return;
    }
    unreadAfter = unread ? (chat.read_in ?? null) : null;
    if (!(await show(unread ? (chat.read_in ?? null) : null))) return;
    await tick();
    const line = scroller?.querySelector('.unread');
    if (line) place(line, 0.3);
    else await toBottom();
    read();
  }

  async function loadOlder() {
    const first = messages[0];
    if (busyOlder || !older || !first || !scroller) return;
    busyOlder = true;
    try {
      const page = await history('older', first.id);
      const fresh = page.messages.filter((m) => m.id < first.id);
      older = fresh.length > 0;
      if (fresh.length) {
        // What is on the screen stays where it is.
        const { scrollHeight, scrollTop } = scroller;
        messages = mergeMessages(messages, fresh, false);
        await tick();
        scroller.scrollTop = scrollTop + scroller.scrollHeight - scrollHeight;
      }
    } catch (err) {
      toast((err as Error).message, true);
      older = false;
    }
    busyOlder = false;
  }

  async function loadNewer() {
    if (busyNewer || atEnd) return;
    busyNewer = true;
    try {
      const before = newest;
      const page = await history('newer', before);
      messages = mergeMessages(messages, page.messages, false);
      atBottom = false;
      if (newest === before || newest >= (chat.top ?? 0)) atEnd = true;
    } catch (err) {
      toast((err as Error).message, true);
    }
    busyNewer = false;
  }

  /** Loads the newest messages again: new ones, edits, reactions and deletions. */
  async function refresh(follow = false) {
    if (!atEnd && !follow) return;
    const page = await history('older', 0);
    const oldest = Math.min(...page.messages.map((m) => m.id));
    const stay = follow || away() < 120;
    // More arrived than one page holds: start again at the end, or leave the gap to scrolling.
    if (page.more && oldest > newest && messages.length) {
      if (!stay) {
        atEnd = false;
        return;
      }
      messages = [];
      older = true;
    } else if (!atEnd) {
      messages = [];
      older = page.messages.length > 0;
    }
    atEnd = true;
    const before = messages;
    messages = mergeMessages(messages, page.messages, true);
    if (stay && messages !== before) await toBottom(!follow && before.length > 0);
    read();
  }

  /** Shows the outcome of something done here, also in the list of chats. */
  async function settle(follow = false) {
    await Promise.allSettled([
      refresh(follow),
      ask<{ chat: Dialog | null }>(label, chat, 'dialog').then((res) => res.chat && onchange(res.chat)),
    ]);
  }

  let polls = 0;
  async function poll() {
    if (loading || failure) return;
    const { chat: line } = await ask<{ chat: Dialog | null }>(label, chat, 'dialog');
    if (line) onchange(line);
    polls += 1;
    // Edits and reactions do not change the newest message; they are looked for less often.
    if (line && ((line.top ?? 0) !== newest || polls % 5 === 0)) await refresh();
  }

  onMount(() => {
    if (chat.locked) {
      loading = false;
      return;
    }
    open();
    ask<Page>(label, chat, 'search', { only: 'pinned' }).then(
      (page) => (pinned = page.messages),
      () => undefined,
    );
    const stop = repeat(3500, poll);
    const seen = () => read();
    document.addEventListener('visibilitychange', seen);
    return () => {
      stop();
      clearTimeout(readTimer);
      document.removeEventListener('visibilitychange', seen);
    };
  });

  // ---------------------------------------------------------------------------------------------
  // Reading

  let readTimer = 0;
  // svelte-ignore state_referenced_locally
  let readTo = chat.read_in ?? 0;

  /** Marks what is on the screen as read, once it stands still. */
  function read() {
    clearTimeout(readTimer);
    readTimer = window.setTimeout(async () => {
      if (document.hidden || !scroller || !messages.length) return;
      const bottom = scroller.getBoundingClientRect().bottom;
      let id = 0;
      for (const row of [...scroller.querySelectorAll<HTMLElement>('[data-id]')].reverse()) {
        if (row.getBoundingClientRect().top < bottom - 8) {
          id = Number(row.dataset.id);
          break;
        }
      }
      const [account, seen] = [label, chat];
      const waiting = (seen.unread ?? 0) > 0 || seen.marked || (seen.mentions ?? 0) > 0;
      if (!waiting || id < readTo || (id === readTo && !seen.marked && !seen.mentions)) return;
      const whole = atEnd && id >= newest;
      try {
        await ask(account, seen, 'read', { id, mentions: whole && !!seen.mentions });
        readTo = id;
        if (seen.marked) await ask(account, seen, 'change', { what: 'unread', on: false });
        if (whole) onchange({ ...seen, read_in: id, unread: 0, mentions: 0, marked: false });
      } catch {
        // The next look tries again.
      }
    }, 400);
  }

  function onscroll() {
    if (!scroller) return;
    nearBottom = away() < 200;
    if (away() < 8) atBottom = true;
    else if (scroller.scrollTop < lastTop) atBottom = false;
    lastTop = scroller.scrollTop;
    if (scroller.scrollTop < 800) loadOlder();
    if (away() < 800) loadNewer();
    read();
  }

  async function mark(id: number) {
    await tick();
    const row = [...(scroller?.querySelectorAll<HTMLElement>('[data-id]') ?? [])].find(
      (r) => Number(r.dataset.first) <= id && id <= Number(r.dataset.id),
    );
    if (!row) {
      toast('This message is no longer there.', true);
      return;
    }
    place(row, 0.5);
    highlighted = null;
    await tick();
    highlighted = id;
    setTimeout(() => highlighted === id && (highlighted = null), 1700);
  }

  async function jump(id: number) {
    if (!messages.some((m) => m.id === id)) {
      loading = true;
      if (!(await show(id))) return;
    }
    await mark(id);
  }

  async function latest() {
    if (atEnd) await toBottom(true);
    else await refresh(true).catch((err: Error) => toast(err.message, true));
  }

  // ---------------------------------------------------------------------------------------------
  // Writing

  async function attempt(what: string, body: Record<string, unknown>): Promise<boolean> {
    try {
      await ask(label, chat, what, body);
    } catch (err) {
      toast((err as Error).message, true);
      return false;
    }
    await settle();
    return true;
  }

  async function send(text: string) {
    if (editing) {
      const { id, edit } = editing;
      busy = true;
      if (await attempt('edit', { id, text, plain: !!edit?.plain })) editing = null;
      busy = false;
      return;
    }
    await write(text);
  }

  async function write(text: string) {
    // Another chat may be opened before the answer comes.
    const [account, to, answers] = [label, chat, reply];
    const draft = `${account}:${to.id}`;
    // The same message sent again after a lost answer has the same number, and Telegram takes it
    // only once.
    const known = `${draft}:${text}`;
    const number = unsent.get(known) ?? Math.floor(Math.random() * Number.MAX_SAFE_INTEGER);
    unsent.set(known, number);
    reply = null;
    nextPending += 1;
    const key = nextPending;
    pending.push({ key, text });
    await toBottom();
    try {
      await ask(account, to, 'send', { text, reply_to: answers?.id ?? null, key: number });
      unsent.delete(known);
    } catch (err) {
      if (composer) {
        composer.restore(text);
        reply ??= answers;
      } else {
        keepDraft(draft, text);
      }
      toast((err as Error).message, true);
    }
    if (!composer) return;
    if (!unsent.has(known)) await settle(true);
    pending = pending.filter((p) => p.key !== key);
    unreadAfter = null;
  }

  async function attach(files: File[], text: string) {
    if (!files.length) return;
    chosen = await choose(files.slice(0, 50));
    caption = text;
  }

  const actions: Actions = {
    open: (who, message) => {
      showInfo = false;
      onopen(who, message);
    },
    jump,
    view: (message) => (viewing = message.id),
    menu: (message, at) => (menu = { message, at }),
    react: (message, emoji) => attempt('react', { id: message.id, emoji }),
    press: async (message, button) => {
      if (button.copy !== undefined) {
        await copy(button.copy);
      } else if (button.url) {
        const url = safeUrl(button.url);
        if (url) window.open(url, '_blank', 'noreferrer,noopener');
      } else if (button.data !== undefined) {
        try {
          const res = await ask<{ text: string | null; alert: boolean; url: string | null }>(
            label,
            chat,
            'press',
            { id: message.id, data: button.data },
          );
          const url = res.url ? safeUrl(res.url) : null;
          if (url) window.open(url, '_blank', 'noreferrer,noopener');
          if (res.text && res.alert) answer = res.text;
          else if (res.text) toast(res.text);
          await refresh();
        } catch (err) {
          toast((err as Error).message, true);
        }
      }
    },
    vote: async (message, options) => {
      await attempt('vote', { id: message.id, options });
    },
    search: (text) => {
      searching = true;
      query = text;
    },
    command: (text) => write(text),
  };

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast('Copied to clipboard');
    } catch {
      toast('Select the text and copy it.', true);
    }
  }

  const albumOf = (m: Message) =>
    m.group ? messages.filter((o) => o.group === m.group).map((o) => o.id) : [m.id];

  function itemsFor(m: Message): MenuItem[] {
    const items: MenuItem[] = [];
    const media = m.media;
    const open = !chat.protected && !m.protected;
    if (chat.send) items.push({ label: 'Reply', icon: Reply, onclick: () => ((editing = null), (reply = m)) });
    const editable = m.out && !m.forwarded && !!m.text && media?.kind !== 'poll';
    if (editable && chat.send) {
      items.push({ label: 'Edit', icon: Pencil, onclick: () => ((reply = null), (editing = m)) });
    }
    if (m.text) items.push({ label: 'Copy text', icon: Copy, onclick: () => copy(m.text ?? '') });
    if (open && (media?.kind === 'photo' || isFile(media))) {
      const src = media.kind === 'photo' ? media.full : media.src;
      items.push({ label: 'Download', icon: Download, href: downloadLink(src) });
    }
    if (chat.pin) {
      items.push(
        m.pinned
          ? { label: 'Unpin', icon: PinOff, onclick: () => pin(m, false) }
          : { label: 'Pin', icon: Pin, onclick: () => pin(m, true) },
      );
    }
    if (open) items.push({ label: 'Forward', icon: Forward, onclick: () => (forwarding = albumOf(m)) });
    items.push({
      label: 'Select',
      icon: ListChecks,
      onclick: () => {
        selecting = true;
        selected = albumOf(m);
      },
    });
    if (m.out || chat.delete || person || chat.kind === 'saved') {
      items.push({ label: 'Delete', icon: Trash, danger: true, onclick: () => askDelete(albumOf(m)) });
    }
    return items;
  }

  async function pin(m: Message, on: boolean) {
    if (!(await attempt('pin', { id: m.id, on }))) return;
    const rest = pinned.filter((p) => p.id !== m.id);
    pinned = on ? [m, ...rest].sort((a, b) => b.id - a.id) : rest;
    pinnedAt = 0;
    toast(on ? 'Pinned' : 'Unpinned');
  }

  function askDelete(ids: number[]) {
    everyone = true;
    deleting = ids;
  }

  function endSelecting() {
    selecting = false;
    selected = [];
  }

  async function remove() {
    if (!deleting) return;
    busy = true;
    const ids = deleting;
    if (await attempt('delete', { ids, everyone })) {
      messages = messages.filter((m) => !ids.includes(m.id));
      endSelecting();
      deleting = null;
    }
    busy = false;
  }

  async function forward(to: Dialog) {
    if (!forwarding) return;
    busy = true;
    try {
      await ask(label, chat, 'forward', { ids: forwarding, to: to.id, to_hash: to.hash });
      toast(`Forwarded to ${chatTitle(to)}`);
      forwarding = null;
      endSelecting();
      if (to.id === chat.id) await refresh();
      else onopenchat(to);
    } catch (err) {
      toast((err as Error).message, true);
    }
    busy = false;
  }

  function select(row: Message[]) {
    const ids = row.map((m) => m.id);
    selected = ids.every((id) => selected.includes(id))
      ? selected.filter((id) => !ids.includes(id))
      : [...selected, ...ids].slice(0, 100);
    if (!selected.length) selecting = false;
  }

  const chosenMessages = $derived(messages.filter((m) => selected.includes(m.id)));
  const mayDelete = $derived(
    person || chat.kind === 'saved' || chat.delete || chosenMessages.every((m) => m.out),
  );

  // ---------------------------------------------------------------------------------------------
  // Search in this chat

  $effect(() => {
    const q = query.trim();
    hits = null;
    if (!searching || !q) return;
    const timer = setTimeout(async () => {
      try {
        const page = await ask<Page>(label, chat, 'search', { query: q });
        if (q === query.trim()) hits = page.messages;
      } catch (err) {
        hits = [];
        toast((err as Error).message, true);
      }
    }, 350);
    return () => clearTimeout(timer);
  });

  function closeSearch() {
    searching = false;
    query = '';
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    if (viewing !== null || showInfo || deleting || forwarding || chosen || menu || answer) return;
    if (selecting) endSelecting();
    else if (searching) closeSearch();
    else onback();
  }

  const dragged = (event: DragEvent) =>
    chat.media && !!event.dataTransfer?.types.includes('Files');
</script>

<svelte:window {onkeydown} />

<section
  class="conversation"
  aria-label={chatTitle(chat)}
  ondragover={(event) => {
    if (!dragged(event)) return;
    event.preventDefault();
    dropping = true;
  }}
  ondragleave={(event) => {
    if (!event.currentTarget.contains(event.relatedTarget as globalThis.Node | null)) dropping = false;
  }}
  ondrop={(event) => {
    dropping = false;
    if (!dragged(event)) return;
    event.preventDefault();
    attach([...(event.dataTransfer?.files ?? [])], '');
  }}
>
  <header class="bar">
    <span class="back">
      <Button variant="text" round aria-label="Back to the chats" onclick={onback}>
        <ArrowLeft size={24} />
      </Button>
    </span>
    {#if searching}
      <input
        class="search"
        type="search"
        placeholder="Search in this chat"
        aria-label="Search in this chat"
        bind:value={query}
        {@attach (input: HTMLInputElement) => input.focus()}
      />
      <Button variant="text" round aria-label="Close the search" onclick={closeSearch}>
        <X size={22} />
      </Button>
    {:else}
      <button type="button" class="who" disabled={chat.locked} onclick={() => (showInfo = true)}>
        <ChatIcon {chat} size={2.625} />
        <span class="who-text">
          <strong>{chatTitle(chat)}</strong>
          <span class:online={statusText(chat) === 'online'}>{statusText(chat)}</span>
        </span>
      </button>
      {#if !chat.locked}
        <Button variant="text" round aria-label="Search in this chat" onclick={() => (searching = true)}>
          <Search size={22} />
        </Button>
        <Button
          variant="text"
          round
          aria-label="More about this chat"
          aria-haspopup="menu"
          onclick={(event: MouseEvent) => onmenu(chat, event)}
        >
          <Ellipsis size={22} />
        </Button>
      {/if}
    {/if}
  </header>

  {#if pinned.length && !searching}
    {@const shown = pinned[pinnedAt % pinned.length] as Message}
    <button
      type="button"
      class="pinned"
      onclick={() => {
        jump(shown.id);
        pinnedAt += 1;
      }}
    >
      <Pin size={18} />
      <span>
        <strong>Pinned message{pinned.length > 1 ? ` ${(pinnedAt % pinned.length) + 1} of ${pinned.length}` : ''}</strong>
        <span>{shown.text || 'Media'}</span>
      </span>
    </button>
  {/if}

  {#if searching && query.trim()}
    <div class="hits">
      {#if hits === null}
        <div class="wait"><Spinner size={2} /></div>
      {:else}
        {#each hits as hit (hit.id)}
          <ListItem
            title={hit.text || hit.service || 'Media'}
            subtitle="{hit.out ? 'You' : (hit.from?.name ?? chatTitle(chat))}, {listTime(hit.date)}"
            onclick={() => {
              closeSearch();
              jump(hit.id);
            }}
          />
        {:else}
          <p class="empty-hits">Nothing found.</p>
        {/each}
      {/if}
    </div>
  {:else}
    <div class="messages" bind:this={scroller} {onscroll} {@attach holdBottom}>
      <div class="space"></div>
      {#if loading}
        <div class="center"><span class="pill"><Spinner size={1.75} /></span></div>
      {:else if chat.locked}
        <div class="center">
          <div class="card">
            <Lock size={28} />
            <p><strong>Login codes are not shown on a server</strong></p>
            <p>Whoever reads them can log in to your account. Open this chat in the Telegram app on your phone.</p>
          </div>
        </div>
      {:else if failure}
        <div class="center">
          <div class="card" role="alert">
            <p>{failure}</p>
            <Button variant="tint" size="small" onclick={open}>Try again</Button>
          </div>
        </div>
      {:else if !messages.length && !pending.length}
        <div class="center"><span class="pill">No messages here yet</span></div>
      {/if}
      {#each days as { day, text, rows } (day)}
        <div>
          <div class="day"><span class="pill">{text}</span></div>
          {#each rows as row (row.key)}
            {#if row.kind === 'unread'}
              <div class="unread">Unread messages</div>
            {:else if row.kind === 'service'}
              <div class="service" data-id={row.message.id} data-first={row.message.id}>
                <span class="pill">{row.message.service}</span>
              </div>
            {:else}
              <Bubble
                messages={row.messages}
                {chat}
                first={row.first}
                last={row.last}
                {actions}
                {selecting}
                highlighted={row.messages.some((m) => m.id === highlighted)}
                selected={row.messages.every((m) => selected.includes(m.id))}
                onselect={() => select(row.messages)}
              />
            {/if}
          {/each}
        </div>
      {/each}
      {#each pending as p (p.key)}
        <div class="pending" aria-label="Sending"><p>{p.text}</p><Spinner size={0.875} /></div>
      {/each}
    </div>
    {#if (!nearBottom || !atEnd) && !loading && !failure && messages.length}
      <div class="down">
        <button type="button" aria-label="Go to the newest message" onclick={latest}>
          <ArrowDown size={22} />
          {#if chat.unread}<span>{chat.unread}</span>{/if}
        </button>
      </div>
    {/if}
  {/if}

  {#if selecting}
    <div class="selection">
      <Button variant="text" round aria-label="Stop selecting" onclick={endSelecting}><X size={22} /></Button>
      <span>{selected.length} selected</span>
      {#if !chat.protected}
        <Button variant="text" size="small" onclick={() => (forwarding = [...selected])}>
          <Forward size={18} /> Forward
        </Button>
      {/if}
      {#if mayDelete}
        <Button variant="danger-text" size="small" onclick={() => askDelete([...selected])}>
          <Trash size={18} /> Delete
        </Button>
      {/if}
    </div>
  {:else if chat.join}
    <div class="foot">
      <Button
        variant="text"
        loading={busy}
        onclick={async () => {
          busy = true;
          await onjoin();
          busy = false;
        }}>Join {chat.kind}</Button
      >
    </div>
  {:else if chat.send && chat.kind === 'bot' && !loading && !failure && !messages.length}
    <div class="foot"><Button variant="text" onclick={() => send('/start')}>Start</Button></div>
  {:else if chat.send}
    <Composer
      bind:this={composer}
      draftKey="{label}:{chat.id}"
      media={chat.media}
      placeholder={chat.kind === 'channel' ? 'Post to the channel' : 'Message'}
      {reply}
      {editing}
      {keyboard}
      onsend={send}
      onfiles={attach}
      oncancel={() => ((reply = null), (editing = null))}
      oneditlast={() => {
        const last = messages.findLast((m) => m.out && m.text && !m.forwarded);
        if (last) editing = last;
      }}
    />
  {:else if !chat.locked}
    <p class="foot note">
      {chat.kind === 'channel' ? 'Only admins can write in this channel.' : 'You cannot write in this chat.'}
    </p>
  {/if}

  {#if dropping}<div class="drop" aria-hidden="true"><p>Drop files here to send them</p></div>{/if}
</section>

{#if menu}
  {@const { message, at } = menu}
  <Menu {at} label="Message" items={itemsFor(message)} onclose={() => (menu = null)}>
    {#snippet header()}
      <div class="faces" role="group" aria-label="React">
        {#each REACTIONS as emoji (emoji)}
          {@const mine = message.reactions?.some((r) => r.mine && r.emoji === emoji) ?? false}
          <button
            type="button"
            aria-pressed={mine}
            aria-label="React with {emoji}"
            onclick={() => {
              actions.react(message, mine ? null : emoji);
              menu = null;
            }}>{emoji}</button
          >
        {/each}
      </div>
    {/snippet}
  </Menu>
{/if}

{#if viewing !== null}
  <Viewer
    messages={visuals.some((m) => m.id === viewing)
      ? visuals
      : pinned.filter((m) => m.id === viewing)}
    start={viewing}
    locked={chat.protected}
    onclose={() => (viewing = null)}
  />
{/if}

{#if showInfo}
  <ChatInfo
    {label}
    {chat}
    actions={{
      ...actions,
      view: async (message) => {
        showInfo = false;
        await jump(message.id);
        viewing = message.id;
      },
    }}
    onclose={() => (showInfo = false)}
  />
{/if}

{#if chosen}
  <SendFiles
    {label}
    {chat}
    bind:chosen
    bind:caption
    replyTo={reply?.id ?? null}
    onclose={() => (chosen = null)}
    onsent={() => {
      chosen = null;
      reply = null;
      composer?.clear();
      settle(true);
    }}
  />
{/if}

{#if forwarding}
  <ForwardTo
    {label}
    {chats}
    {busy}
    count={forwarding.length}
    onchoose={forward}
    onclose={() => !busy && (forwarding = null)}
  />
{/if}

<Modal
  open={deleting !== null}
  title={deleting?.length === 1 ? 'Delete message' : `Delete ${deleting?.length ?? 0} messages`}
  onclose={() => !busy && (deleting = null)}
>
  <p class="modal-text">
    {chat.kind === 'group' || chat.kind === 'channel'
      ? 'This deletes it for everyone in the chat.'
      : 'This cannot be undone.'}
  </p>
  {#if chat.kind === 'user' || chat.kind === 'bot'}
    <ListItem
      role="checkbox"
      checked={everyone}
      title="Also delete for {chatTitle(chat)}"
      onclick={() => (everyone = !everyone)}
    >
      {#snippet icon()}<RadioMark checked={everyone} />{/snippet}
    </ListItem>
  {/if}
  {#snippet footer()}
    <Button variant="text" size="small" disabled={busy} onclick={() => (deleting = null)}>Cancel</Button>
    <Button variant="danger-text" size="small" loading={busy} onclick={remove}>Delete</Button>
  {/snippet}
</Modal>

<Modal open={answer !== ''} title={chatTitle(chat)} onclose={() => (answer = '')}>
  <p class="modal-text"><Info size={18} /> {answer}</p>
  {#snippet footer()}
    <Button variant="text" size="small" onclick={() => (answer = '')}>OK</Button>
  {/snippet}
</Modal>

<style>
  .conversation {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
    overflow: clip;
  }

  .bar {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.25rem;
    height: 3.5rem;
    padding: 0 0.5rem;
    border-bottom: 1px solid var(--color-borders);
    background: var(--color-background);
  }

  .who {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.75rem;
    min-width: 0;
    height: 100%;
    padding: 0 0.5rem;
    border: 0;
    background: transparent;
    text-align: start;
    cursor: pointer;
  }

  .who:disabled {
    cursor: default;
  }

  .who:focus-visible {
    outline-offset: -3px;
  }

  .who-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .who-text strong {
    font-weight: 500;
    line-height: 1.25rem;
  }

  .who-text strong,
  .who-text span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .who-text span {
    color: var(--color-text-secondary);
    font-size: 0.8125rem;
  }

  .who-text .online {
    color: var(--color-primary);
  }

  .search {
    flex: 1;
    min-width: 0;
    height: 2.5rem;
    padding: 0 1rem;
    border: 2px solid var(--color-primary);
    border-radius: 1.25rem;
    outline: none;
    background: transparent;
    appearance: none;
  }

  .search::-webkit-search-cancel-button {
    display: none;
  }

  .pinned {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.75rem;
    width: 100%;
    padding: 0.375rem 1rem;
    border: 0;
    border-bottom: 1px solid var(--color-borders);
    background: var(--color-background);
    color: var(--color-primary);
    font-size: 0.875rem;
    text-align: start;
    cursor: pointer;
  }

  .pinned > :global(svg) {
    flex-shrink: 0;
  }

  .pinned > span {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .pinned strong {
    font-weight: 500;
  }

  .pinned span span {
    overflow: hidden;
    color: var(--color-text);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .messages {
    position: relative;
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    padding-bottom: 0.5rem;
    overflow-x: hidden;
    overflow-y: auto;
    overflow-anchor: none;
    overscroll-behavior: contain;
  }

  .messages > :global(*) {
    flex-shrink: 0;
  }

  /* Pushes a few messages to the bottom, without cutting off many. */
  .space {
    flex: 1 0 0.5rem;
  }

  .hits {
    position: relative;
    flex: 1;
    min-height: 0;
    padding: 0.5rem;
    overflow-y: auto;
    background: var(--color-background);
  }

  .empty-hits {
    padding: 1.5rem;
    color: var(--color-text-secondary);
    text-align: center;
  }

  .wait {
    display: flex;
    justify-content: center;
    padding: 2rem;
  }

  .center {
    display: flex;
    flex: 1000 0 auto;
    align-items: center;
    justify-content: center;
    padding: 1rem;
  }

  .card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.75rem;
    max-width: 22rem;
    padding: 1.25rem;
    border-radius: var(--radius-default);
    background: var(--color-background);
    text-align: center;
    overflow-wrap: anywhere;
  }

  .card strong {
    font-weight: 500;
  }

  .pill {
    display: inline-flex;
    max-width: 100%;
    padding: 0.1875rem 0.75rem;
    border-radius: 1rem;
    background: var(--color-service);
    color: #ffffff;
    font-size: 0.8125rem;
    font-weight: 500;
    text-align: center;
    overflow-wrap: anywhere;
  }

  .day {
    position: sticky;
    top: 0.25rem;
    z-index: 2;
    display: flex;
    justify-content: center;
    padding: 0.375rem 1rem;
    pointer-events: none;
  }

  .service {
    display: flex;
    justify-content: center;
    padding: 0.25rem 1rem;
  }

  .unread {
    margin: 0.5rem 0;
    padding: 0.25rem;
    background: var(--color-background);
    color: var(--color-text-secondary);
    font-size: 0.875rem;
    font-weight: 500;
    text-align: center;
  }

  .pending {
    display: flex;
    align-items: flex-end;
    align-self: flex-end;
    gap: 0.5rem;
    max-width: min(30rem, calc(100% - 3.5rem));
    margin: 0.125rem 0.75rem;
    padding: 0.3125rem 0.625rem 0.375rem;
    border-radius: 0.9375rem;
    background: var(--color-own);
    font-size: 0.9375rem;
    opacity: 0.75;
  }

  .pending p {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .down {
    position: relative;
    z-index: 3;
    height: 0;
  }

  .down button {
    position: absolute;
    right: 1rem;
    bottom: 1rem;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 3rem;
    height: 3rem;
    border: 0;
    border-radius: 50%;
    background: var(--color-background);
    box-shadow: 0 1px 4px var(--color-shadow);
    color: var(--color-text-secondary);
    cursor: pointer;
  }

  .down span {
    position: absolute;
    top: -0.5rem;
    min-width: 1.375rem;
    padding: 0 0.375rem;
    border-radius: 0.6875rem;
    background: #2e8b3d;
    color: #ffffff;
    font-size: 0.75rem;
    font-weight: 500;
    line-height: 1.375rem;
  }

  .selection {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.5rem;
    padding: 0.375rem 0.5rem;
    border-top: 1px solid var(--color-borders);
    background: var(--color-background);
  }

  .selection span {
    flex: 1;
    white-space: nowrap;
  }

  .foot {
    flex-shrink: 0;
    padding: 0.25rem 0.5rem;
    border-top: 1px solid var(--color-borders);
    background: var(--color-background);
    text-align: center;
  }

  .note {
    padding: 0.875rem;
    color: var(--color-text-secondary);
    font-size: 0.9375rem;
  }

  .drop {
    position: absolute;
    inset: 0;
    z-index: 10;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 1rem;
    border: 3px dashed var(--color-primary);
    background: color-mix(in srgb, var(--color-background) 88%, transparent);
    color: var(--color-primary);
    font-size: 1.25rem;
    font-weight: 500;
    pointer-events: none;
  }

  .faces {
    display: grid;
    grid-template-columns: repeat(8, 1fr);
    padding: 0.25rem;
    border-bottom: 1px solid var(--color-borders);
  }

  .faces button {
    width: 2.125rem;
    height: 2.25rem;
    padding: 0;
    border: 0;
    border-radius: 0.5rem;
    background: transparent;
    font-size: 1.25rem;
    cursor: pointer;
  }

  .faces button:hover,
  .faces button:focus-visible,
  .faces button[aria-pressed='true'] {
    outline: none;
    background: var(--color-item-active);
  }

  .modal-text {
    padding: 0 0.75rem 0.75rem;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  @media (min-width: 56rem) {
    .back {
      display: none;
    }
  }
</style>
