<script lang="ts">
  import { onMount } from 'svelte';
  import Archive from '@lucide/svelte/icons/archive';
  import ArchiveRestore from '@lucide/svelte/icons/archive-restore';
  import Bell from '@lucide/svelte/icons/bell';
  import BellOff from '@lucide/svelte/icons/bell-off';
  import CheckMark from '@lucide/svelte/icons/check';
  import LogOut from '@lucide/svelte/icons/log-out';
  import MailOpen from '@lucide/svelte/icons/mail-open';
  import MessageCircle from '@lucide/svelte/icons/message-circle';
  import Pin from '@lucide/svelte/icons/pin';
  import PinOff from '@lucide/svelte/icons/pin-off';
  import Trash from '@lucide/svelte/icons/trash';
  import Button from '../components/Button.svelte';
  import Menu, { menuAt, type MenuAt, type MenuItem } from '../components/Menu.svelte';
  import Modal from '../components/Modal.svelte';
  import { toast } from '../components/Toast.svelte';
  import { post } from '../lib/api';
  import { repeat } from '../lib/repeat';
  import { ask, chatTitle, mergeDialogs, type Dialog } from '../lib/telegram';
  import ChatList from './ChatList.svelte';
  import Conversation from './Conversation.svelte';

  interface Props {
    accounts: { label: string; name: string }[];
    label: string;
    // The own id of the account, for "Saved Messages".
    self: number | null;
    onlabel: (label: string) => void;
    // A chat fills a small screen.
    onfill: (filled: boolean) => void;
  }

  let { accounts, label, self, onlabel, onfill }: Props = $props();

  type Page = { chats: Dialog[]; next: Record<string, unknown> | null };

  let chats = $state.raw<Dialog[]>([]);
  let next = $state.raw<Page['next']>(null);
  let archived = $state(false);
  let hasArchive = $state(false);
  let loading = $state(true);
  let error = $state('');
  let query = $state('');
  // The open chat, also when it is not in the list.
  let open = $state.raw<Dialog | null>(null);
  let start = $state<number | null>(null);
  // Changes with every opening, so the same chat can be opened at another message.
  let opened = $state(0);
  let menu = $state.raw<{ at: MenuAt; items: MenuItem[]; label: string } | null>(null);
  let leaving = $state.raw<Dialog | null>(null);
  let busy = $state(false);
  let run = 0;

  $effect(() => onfill(open !== null));

  const list = (after: Page['next']) => post<Page>('/tg/dialogs', { label, archived, after });

  async function load() {
    run += 1;
    const mine = run;
    loading = true;
    error = '';
    chats = [];
    next = null;
    try {
      const page = await list(null);
      if (mine !== run) return;
      ({ chats, next } = page);
    } catch (err) {
      if (mine === run) error = (err as Error).message;
    }
    if (mine === run) loading = false;
  }

  async function more() {
    if (!next || loading) return;
    const mine = run;
    loading = true;
    try {
      const page = await list(next);
      if (mine !== run) return;
      const seen = new Set(chats.map((c) => c.id));
      const fresh = page.chats.filter((c) => !seen.has(c.id));
      chats = [...chats, ...fresh];
      next = fresh.length ? page.next : null;
    } catch (err) {
      if (mine === run) error = (err as Error).message;
    }
    if (mine === run) loading = false;
  }

  async function refresh() {
    if (loading) return;
    if (error) {
      await load();
      return;
    }
    const mine = run;
    const page = await list(null);
    if (mine !== run) return;
    chats = mergeDialogs(chats, page.chats);
    const line = open && page.chats.find((c) => c.id === open?.id);
    if (line) open = line;
  }

  async function lookForArchive() {
    const page = await post<Page>('/tg/dialogs', { label, archived: true }).catch(() => null);
    hasArchive = !!page?.chats.length;
  }

  onMount(() => {
    load().then(lookForArchive);
    const stop = repeat(10_000, refresh);
    return () => {
      stop();
      onfill(false);
      document.title = title;
    };
  });

  const title = document.title;
  const waiting = $derived(chats.filter((c) => !c.muted && (c.unread || c.marked)).length);
  $effect(() => {
    document.title = waiting ? `(${waiting}) ${title}` : title;
  });

  function show(chat: Dialog, message?: number) {
    open = chats.find((c) => c.id === chat.id) ?? chat;
    start = message ?? null;
    opened += 1;
  }

  async function find(who: string | number, message?: number) {
    if (typeof who === 'number') {
      const known = chats.find((c) => c.id === who);
      if (known) show(known, message);
      else {
        try {
          const { chat } = await post<{ chat: Dialog | null }>('/tg/info', { label, chat: who });
          if (chat) show(chat, message);
        } catch (err) {
          toast((err as Error).message, true);
        }
      }
      return;
    }
    try {
      const { chat } = await post<{ chat: Dialog }>('/tg/resolve', { label, query: who });
      show(chat, message);
    } catch (err) {
      toast((err as Error).message, true);
    }
  }

  function changed(line: Dialog) {
    // Chats that were only looked up are not lines of the list.
    chats = chats.map((c) => (c.id === line.id ? line : c));
    if (open?.id === line.id) open = { ...open, ...line };
  }

  async function change(chat: Dialog, what: string, on: boolean, patch: Partial<Dialog>, text: string) {
    try {
      await ask(label, chat, 'change', { what, on });
      changed({ ...chat, ...patch });
      if (what === 'pin' || what === 'archive') {
        if (what === 'archive') {
          chats = chats.filter((c) => c.id !== chat.id);
          hasArchive ||= on;
        }
        await refresh().catch(() => undefined);
      }
      toast(text);
    } catch (err) {
      toast((err as Error).message, true);
    }
  }

  function chatMenu(chat: Dialog, event: MouseEvent) {
    const items: MenuItem[] = [
      chat.muted
        ? { label: 'Unmute', icon: Bell, onclick: () => change(chat, 'mute', false, { muted: false }, 'Notifications are on') }
        : { label: 'Mute', icon: BellOff, onclick: () => change(chat, 'mute', true, { muted: true }, 'Notifications are off') },
    ];
    if (chat.pinned !== undefined) {
      items.push(
        chat.pinned
          ? { label: 'Unpin chat', icon: PinOff, onclick: () => change(chat, 'pin', false, { pinned: false }, 'Unpinned') }
          : { label: 'Pin chat', icon: Pin, onclick: () => change(chat, 'pin', true, { pinned: true }, 'Pinned') },
        chat.archived
          ? { label: 'Take out of the archive', icon: ArchiveRestore, onclick: () => change(chat, 'archive', false, { archived: false }, 'Moved to your chats') }
          : { label: 'Archive', icon: Archive, onclick: () => change(chat, 'archive', true, { archived: true }, 'Archived') },
      );
      if (!chat.unread && !chat.marked) {
        items.push({
          label: 'Mark as unread',
          icon: MailOpen,
          onclick: () => {
            if (open?.id === chat.id) open = null;
            change(chat, 'unread', true, { marked: true }, 'Marked as unread');
          },
        });
      }
    }
    const person = chat.kind === 'user' || chat.kind === 'bot';
    if (person && !chat.locked) {
      items.push({ label: 'Delete chat', icon: Trash, danger: true, onclick: () => (leaving = chat) });
    } else if ((chat.kind === 'group' || chat.kind === 'channel') && !chat.left) {
      items.push({ label: `Leave ${chat.kind}`, icon: LogOut, danger: true, onclick: () => (leaving = chat) });
    }
    if (chat.locked) items.splice(0);
    if (items.length) menu = { at: menuAt(event), items, label: chatTitle(chat) };
  }

  async function leave() {
    const chat = leaving;
    if (!chat) return;
    busy = true;
    const person = chat.kind === 'user' || chat.kind === 'bot';
    try {
      await ask(label, chat, 'change', { what: person ? 'history' : 'member', on: false });
      chats = chats.filter((c) => c.id !== chat.id);
      if (open?.id === chat.id) open = null;
      toast(person ? 'The chat was deleted' : `You left ${chat.title}`);
      leaving = null;
    } catch (err) {
      toast((err as Error).message, true);
    }
    busy = false;
  }

  async function join() {
    const chat = open;
    if (!chat) return;
    try {
      await ask(label, chat, 'change', { what: 'member', on: true });
      const { chat: line } = await ask<{ chat: Dialog | null }>(label, chat, 'dialog');
      if (line && open?.id === chat.id) open = line;
      await refresh();
    } catch (err) {
      toast((err as Error).message, true);
    }
  }

  function accountMenu(event: MouseEvent) {
    menu = {
      at: menuAt(event),
      label: 'Account',
      items: accounts.map((a) => ({
        label: a.name,
        ...(a.label === label ? { icon: CheckMark } : {}),
        onclick: () => a.label !== label && onlabel(a.label),
      })),
    };
  }

  // Saved Messages can be forwarded to also when it is far down the list.
  const targets = $derived.by(() => {
    if (self === null || chats.some((c) => c.kind === 'saved')) return chats;
    const saved: Dialog = {
      id: self, hash: null, title: 'Saved Messages', kind: 'saved', username: null, photo: null,
      members: null, status: null, verified: false, forum: false, left: false, join: false,
      protected: false, locked: false, send: true, media: true, pin: true, delete: true,
    };
    return [saved, ...chats];
  });
</script>

<div class="messenger" class:open={open !== null}>
  <div class="chats">
    <ChatList
      {label}
      account={accounts.length > 1 ? (accounts.find((a) => a.label === label)?.name ?? label) : null}
      {chats}
      {archived}
      {hasArchive}
      active={open?.id ?? null}
      {loading}
      more={next !== null}
      {error}
      bind:query
      onopen={show}
      onmenu={chatMenu}
      onmore={more}
      onretry={load}
      onarchive={(on) => {
        archived = on;
        load();
      }}
      onaccount={accountMenu}
    />
  </div>
  <div class="chat">
    <div class="paper" aria-hidden="true"></div>
    {#if open}
      {#key `${open.id}:${opened}`}
        <Conversation
          {label}
          chat={open}
          chats={targets}
          {start}
          onback={() => (open = null)}
          onchange={changed}
          onopen={find}
          onopenchat={(chat) => show(chat)}
          onmenu={chatMenu}
          onjoin={join}
        />
      {/key}
    {:else}
      <div class="nothing">
        <span><MessageCircle size={18} /> Choose a chat to start</span>
      </div>
    {/if}
  </div>
</div>

{#if menu}
  <Menu at={menu.at} items={menu.items} label={menu.label} onclose={() => (menu = null)} />
{/if}

<Modal
  open={leaving !== null}
  title={leaving?.kind === 'user' || leaving?.kind === 'bot' ? 'Delete chat' : `Leave ${leaving?.kind}`}
  onclose={() => !busy && (leaving = null)}
>
  <p class="modal-text">
    {leaving?.kind === 'user' || leaving?.kind === 'bot'
      ? `Delete the chat with ${leaving?.title} from your account? They keep their copy.`
      : `Leave ${leaving?.title}? You may need an invitation to come back.`}
  </p>
  {#snippet footer()}
    <Button variant="text" size="small" disabled={busy} onclick={() => (leaving = null)}>Cancel</Button>
    <Button variant="danger-text" size="small" loading={busy} onclick={leave}>
      {leaving?.kind === 'user' || leaving?.kind === 'bot' ? 'Delete' : 'Leave'}
    </Button>
  {/snippet}
</Modal>

<style>
  .messenger {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .chats {
    flex: 1;
    min-width: 0;
  }

  .chat {
    position: relative;
    display: none;
    flex: 1;
    min-width: 0;
    background: var(--color-background-secondary);
  }

  .open .chats {
    display: none;
  }

  .open .chat {
    display: block;
  }

  .paper {
    position: absolute;
    inset: 0;
    background:
      radial-gradient(circle at 15% 20%, var(--wallpaper-1) 0, transparent 55%),
      radial-gradient(circle at 85% 15%, var(--wallpaper-3) 0, transparent 50%),
      radial-gradient(circle at 80% 85%, var(--wallpaper-2) 0, transparent 55%),
      radial-gradient(circle at 20% 80%, var(--wallpaper-4) 0, transparent 55%),
      var(--wallpaper-2);
    opacity: 0.55;
  }

  :global([data-theme='dark']) .paper {
    opacity: 0.14;
  }

  .nothing {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
  }

  .nothing span {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.375rem 0.875rem;
    border-radius: 1rem;
    background: var(--color-service);
    color: #ffffff;
    font-size: 0.9375rem;
    font-weight: 500;
  }

  .modal-text {
    padding: 0 0.75rem 0.75rem;
    overflow-wrap: anywhere;
  }

  @media (min-width: 56rem) {
    .chats,
    .open .chats {
      display: block;
      flex: 0 0 23rem;
      border-inline-end: 1px solid var(--color-borders);
    }

    .chat {
      display: block;
    }
  }
</style>
