<script lang="ts">
  import Archive from '@lucide/svelte/icons/archive';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import Search from '@lucide/svelte/icons/search';
  import X from '@lucide/svelte/icons/x';
  import Button from '../components/Button.svelte';
  import ListItem from '../components/ListItem.svelte';
  import Spinner from '../components/Spinner.svelte';
  import { post } from '../lib/api';
  import { chatTitle, type Dialog, type Hit } from '../lib/telegram';
  import ChatLine from './ChatLine.svelte';

  interface Props {
    label: string;
    // The name on the button that switches accounts; none with a single account.
    account: string | null;
    chats: Dialog[];
    archived: boolean;
    hasArchive: boolean;
    active: number | null;
    loading: boolean;
    more: boolean;
    error: string;
    query: string;
    onopen: (chat: Dialog, message?: number) => void;
    onmenu: (chat: Dialog, event: MouseEvent) => void;
    onmore: () => void;
    onretry: () => void;
    onarchive: (on: boolean) => void;
    onaccount: (event: MouseEvent) => void;
  }

  let {
    label,
    account,
    chats,
    archived,
    hasArchive,
    active,
    loading,
    more,
    error,
    query = $bindable(),
    onopen,
    onmenu,
    onmore,
    onretry,
    onarchive,
    onaccount,
  }: Props = $props();

  let found = $state.raw<{ mine: Dialog[]; public: Dialog[] }>({ mine: [], public: [] });
  let hits = $state.raw<Hit[]>([]);
  let next = $state.raw<Record<string, unknown> | null>(null);
  let searching = $state(false);
  let searchError = $state('');
  let run = 0;

  const words = $derived(query.trim());
  const local = $derived(
    words
      ? chats.filter((c) =>
          `${chatTitle(c)} ${c.username ?? ''}`
            .toLowerCase()
            .includes(words.toLowerCase().replace(/^@/, '')),
        )
      : [],
  );
  const people = $derived.by(() => {
    const seen = new Set(local.map((c) => c.id));
    return [...local, ...found.mine.filter((c) => !seen.has(c.id))];
  });
  const strangers = $derived.by(() => {
    const seen = new Set(people.map((c) => c.id));
    return found.public.filter((c) => !seen.has(c.id));
  });

  type Results = { results: Hit[]; next: Record<string, unknown> | null };

  $effect(() => {
    const q = words;
    run += 1;
    const mine = run;
    found = { mine: [], public: [] };
    hits = [];
    next = null;
    searchError = '';
    searching = q.length > 1;
    if (q.length < 2) return;
    const timer = setTimeout(async () => {
      const [names, texts] = await Promise.allSettled([
        post<{ mine: Dialog[]; public: Dialog[] }>('/tg/find', { label, query: q }),
        post<Results>('/tg/search', { label, query: q }),
      ]);
      if (mine !== run) return;
      if (names.status === 'fulfilled') found = names.value;
      if (texts.status === 'fulfilled') ({ results: hits, next } = texts.value);
      else searchError = (texts.reason as Error).message;
      searching = false;
    }, 350);
    return () => clearTimeout(timer);
  });

  async function moreHits() {
    if (!next || searching) return;
    searching = true;
    const mine = run;
    try {
      const page = await post<Results>('/tg/search', { label, query: words, ...next });
      if (mine === run) {
        hits = [...hits, ...page.results];
        next = page.results.length ? page.next : null;
      }
    } catch (err) {
      if (mine === run) searchError = (err as Error).message;
    }
    if (mine === run) searching = false;
  }

  function onscroll(event: Event) {
    const list = event.currentTarget as HTMLElement;
    if (list.scrollHeight - list.scrollTop - list.clientHeight > 900) return;
    if (words) moreHits();
    else if (more && !loading) onmore();
  }

  // The arrow keys move through the list, like in the Telegram apps.
  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp') return;
    const all = [...(event.currentTarget as HTMLElement).querySelectorAll<HTMLElement>('button')];
    const at = all.indexOf(document.activeElement as HTMLElement);
    if (at < 0) return;
    event.preventDefault();
    all[at + (event.key === 'ArrowDown' ? 1 : -1)]?.focus();
  }
</script>

<div class="side">
  <div class="head">
    {#if archived}
      <Button variant="text" round aria-label="Back to all chats" onclick={() => onarchive(false)}>
        <ArrowLeft size={24} />
      </Button>
      <h2>Archived chats</h2>
    {:else}
      <label class="search">
        <Search size={20} />
        <input type="search" placeholder="Search" aria-label="Search chats and messages" bind:value={query} />
        {#if query}
          <button type="button" aria-label="Clear the search" onclick={() => (query = '')}>
            <X size={18} />
          </button>
        {/if}
      </label>
    {/if}
    {#if account !== null}
      <button type="button" class="account" aria-haspopup="menu" title="Switch account" onclick={onaccount}>
        <span>{account}</span><ChevronDown size={16} />
      </button>
    {/if}
  </div>

  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <nav class="list" aria-label="Chats" {onscroll} {onkeydown}>
    {#if words}
      {#if people.length}
        <h3>Chats</h3>
        {#each people as chat (chat.id)}
          <ChatLine {chat} active={chat.id === active} onclick={() => onopen(chat)} />
        {/each}
      {/if}
      {#if strangers.length}
        <h3>More on Telegram</h3>
        {#each strangers as chat (chat.id)}
          <ChatLine {chat} active={chat.id === active} onclick={() => onopen(chat)} />
        {/each}
      {/if}
      {#if hits.length}
        <h3>Messages</h3>
        {#each hits as hit (`${hit.chat.id}:${hit.id}`)}
          <ChatLine chat={hit.chat} line={hit} onclick={() => onopen(hit.chat, hit.id)} />
        {/each}
      {/if}
      {#if searching}
        <div class="wait"><Spinner size={1.75} /></div>
      {:else if searchError}
        <p class="note" role="alert">{searchError}</p>
      {:else if !people.length && !strangers.length && !hits.length}
        <p class="note">
          {words.length > 1 ? `Nothing found for “${words}”.` : 'Type one more letter.'}
        </p>
      {/if}
    {:else}
      {#if hasArchive && !archived}
        <ListItem title="Archived chats" onclick={() => onarchive(true)}>
          {#snippet icon()}<Archive />{/snippet}
        </ListItem>
      {/if}
      {#each chats as chat (chat.id)}
        <ChatLine
          {chat}
          active={chat.id === active}
          onclick={() => onopen(chat)}
          onmenu={(event) => onmenu(chat, event)}
        />
      {/each}
      {#if loading}
        <div class="wait"><Spinner size={1.75} /></div>
      {:else if error}
        <div class="note" role="alert">
          <p>{error}</p>
          <Button variant="tint" size="small" onclick={onretry}>Try again</Button>
        </div>
      {:else if !chats.length}
        <p class="note">{archived ? 'No archived chats.' : 'No chats yet.'}</p>
      {/if}
    {/if}
  </nav>
</div>

<style>
  .side {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .head {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.5rem;
    height: 3.5rem;
    padding: 0 0.75rem;
  }

  h2 {
    flex: 1;
    font-size: 1.0625rem;
    font-weight: 500;
  }

  h3 {
    padding: 0.75rem 0.75rem 0.25rem;
    color: var(--color-text-secondary);
    font-size: 0.875rem;
    font-weight: 500;
  }

  .search {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 0.5rem;
    min-width: 0;
    height: 2.5rem;
    padding: 0 0.75rem;
    border: 2px solid transparent;
    border-radius: 1.25rem;
    background: var(--color-chip);
    color: var(--color-text-secondary);
  }

  .search:focus-within {
    border-color: var(--color-primary);
    background: var(--color-background);
  }

  .search input {
    flex: 1;
    min-width: 0;
    border: 0;
    outline: none;
    background: transparent;
    color: var(--color-text);
    appearance: none;
  }

  .search input::-webkit-search-cancel-button {
    display: none;
  }

  .search input::placeholder {
    color: var(--color-text-secondary);
  }

  .search button {
    display: flex;
    padding: 0.25rem;
    border: 0;
    border-radius: 50%;
    background: transparent;
    cursor: pointer;
  }

  .account {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    max-width: 8rem;
    height: 2.25rem;
    padding: 0 0.625rem;
    border: 0;
    border-radius: 1.125rem;
    background: var(--color-primary-tint);
    color: var(--color-primary);
    font-size: 0.875rem;
    font-weight: 500;
    cursor: pointer;
  }

  .account span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .list {
    position: relative;
    flex: 1;
    min-height: 0;
    padding: 0 0.5rem 0.5rem;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .wait {
    display: flex;
    justify-content: center;
    padding: 1.5rem;
  }

  .note {
    padding: 1.5rem 1rem;
    color: var(--color-text-secondary);
    text-align: center;
    overflow-wrap: anywhere;
  }

  .note p {
    margin-bottom: 0.75rem;
  }
</style>
