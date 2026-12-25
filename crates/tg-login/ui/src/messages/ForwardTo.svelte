<script lang="ts">
  import Spinner from '../components/Spinner.svelte';
  import Input from '../components/Input.svelte';
  import Modal from '../components/Modal.svelte';
  import { post } from '../lib/api';
  import { chatTitle, type Dialog } from '../lib/telegram';
  import ChatLine from './ChatLine.svelte';

  interface Props {
    label: string;
    count: number;
    chats: Dialog[];
    busy: boolean;
    onchoose: (chat: Dialog) => void;
    onclose: () => void;
  }

  let { label, count, chats, busy, onchoose, onclose }: Props = $props();

  let query = $state('');
  let found = $state.raw<Dialog[]>([]);

  const shown = $derived.by(() => {
    const q = query.trim().toLowerCase().replace(/^@/, '');
    const mine = chats.filter(
      (c) => !q || `${chatTitle(c)} ${c.username ?? ''}`.toLowerCase().includes(q),
    );
    const seen = new Set(mine.map((c) => c.id));
    const all = [...mine, ...(q ? found.filter((c) => !seen.has(c.id)) : [])];
    // Your own chat first: saving something for later is what forwarding is often for.
    return all.filter((c) => c.send).sort((a, b) => Number(b.kind === 'saved') - Number(a.kind === 'saved'));
  });

  $effect(() => {
    const q = query.trim();
    if (q.length < 2) return;
    const timer = setTimeout(async () => {
      const names = await post<{ mine: Dialog[] }>('/tg/find', { label, query: q }).catch(() => null);
      if (names && q === query.trim()) found = names.mine;
    }, 350);
    return () => clearTimeout(timer);
  });
</script>

<Modal open title={count === 1 ? 'Forward message' : `Forward ${count} messages`} {onclose}>
  {#snippet header()}
    <div class="search"><Input label="Search" data-autofocus bind:value={query} /></div>
  {/snippet}
  {#if busy}
    <div class="wait"><Spinner size={2} /></div>
  {:else}
    {#each shown as chat (chat.id)}
      <ChatLine {chat} onclick={() => onchoose(chat)} />
    {:else}
      <p class="note">No chat with this name that you can write in.</p>
    {/each}
  {/if}
</Modal>

<style>
  .search {
    padding: 0.25rem 1rem 0.5rem;
  }

  .wait {
    display: flex;
    justify-content: center;
    padding: 2rem;
  }

  .note {
    padding: 1rem;
    color: var(--color-text-secondary);
    text-align: center;
  }
</style>
