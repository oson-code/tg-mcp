<script lang="ts">
  import AtSign from '@lucide/svelte/icons/at-sign';
  import Info from '@lucide/svelte/icons/info';
  import Phone from '@lucide/svelte/icons/phone';
  import Avatar from '../components/Avatar.svelte';
  import Button from '../components/Button.svelte';
  import ListItem from '../components/ListItem.svelte';
  import Modal from '../components/Modal.svelte';
  import Spinner from '../components/Spinner.svelte';
  import { toast } from '../components/Toast.svelte';
  import {
    ask,
    chatTitle,
    statusText,
    type Dialog,
    type Info as Details,
    type Message,
  } from '../lib/telegram';
  import type { Actions } from './actions';
  import ChatIcon from './ChatIcon.svelte';
  import Media from './Media.svelte';

  interface Props {
    label: string;
    chat: Dialog;
    actions: Actions;
    onclose: () => void;
  }

  let { label, chat, actions, onclose }: Props = $props();

  type Part = 'photos' | 'files' | 'audio' | 'voice' | 'people';

  let info = $state.raw<Details | null>(null);
  let error = $state('');
  let part = $state<Part>('photos');
  let messages = $state.raw<Message[]>([]);
  let more = $state(false);
  let loading = $state(false);
  let run = 0;

  const parts = $derived<{ id: Part; label: string }[]>([
    { id: 'photos', label: 'Photos' },
    { id: 'files', label: 'Files' },
    { id: 'audio', label: 'Music' },
    { id: 'voice', label: 'Voice' },
    ...(info?.people?.length ? [{ id: 'people' as const, label: 'Members' }] : []),
  ]);

  async function load(before = 0) {
    if (part === 'people') return;
    run += 1;
    const mine = run;
    loading = true;
    if (!before) messages = [];
    try {
      const page = await ask<{ messages: Message[]; more: boolean }>(label, chat, 'search', {
        only: part,
        before,
      });
      if (mine !== run) return;
      messages = [...messages, ...page.messages];
      more = page.more;
    } catch (err) {
      if (mine === run) toast((err as Error).message, true);
    }
    if (mine === run) loading = false;
  }

  $effect(() => {
    ask<Details>(label, chat, 'info').then(
      (i) => (info = i),
      (err: Error) => (error = err.message),
    );
    load();
  });

  function choose(id: Part) {
    if (part === id) return;
    part = id;
    load();
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast('Copied to clipboard');
    } catch {
      toast('Select the text and copy it.', true);
    }
  }
</script>

<Modal open title={chat.kind === 'user' || chat.kind === 'bot' ? 'Profile' : 'About this chat'} wide {onclose}>
  <div class="who">
    <ChatIcon {chat} size={5} />
    <h3>{chatTitle(chat)}</h3>
    <p>{statusText({ ...chat, members: info?.members ?? chat.members }, info?.online)}</p>
  </div>
  {#if error}<p class="note" role="alert">{error}</p>{/if}
  {#if info?.about}
    <ListItem multiline title={info.about} subtitle="About">
      {#snippet icon()}<Info />{/snippet}
    </ListItem>
  {/if}
  {#if chat.username}
    {@const link = `https://t.me/${chat.username}`}
    <ListItem title="@{chat.username}" subtitle="Press to copy the link" onclick={() => copy(link)}>
      {#snippet icon()}<AtSign />{/snippet}
    </ListItem>
  {/if}
  {#if info?.phone}
    {@const phone = info.phone}
    <ListItem title={phone} subtitle="Press to copy" onclick={() => copy(phone)}>
      {#snippet icon()}<Phone />{/snippet}
    </ListItem>
  {/if}

  <div class="parts" role="group" aria-label="What to show">
    {#each parts as p (p.id)}
      <button type="button" aria-pressed={part === p.id} onclick={() => choose(p.id)}>{p.label}</button>
    {/each}
  </div>

  {#if part === 'people'}
    {#each info?.people ?? [] as person (person.id)}
      <ListItem title={person.name} onclick={() => actions.open(person.id)}>
        {#snippet leading()}
          <Avatar title={person.name} id={person.id} photo={person.photo} size={2.625} />
        {/snippet}
      </ListItem>
    {/each}
  {:else}
    <div class={part === 'photos' ? 'grid' : 'files'}>
      {#each messages as message (message.id)}
        <Media {message} {actions} tile={part === 'photos'} />
      {/each}
    </div>
    {#if loading}
      <div class="wait"><Spinner size={1.75} /></div>
    {:else if !messages.length}
      <p class="note">Nothing here yet.</p>
    {:else if more}
      <Button
        variant="text"
        size="small"
        onclick={() => load(Math.min(...messages.map((m) => m.id)))}>Show more</Button
      >
    {/if}
  {/if}
</Modal>

<style>
  .who {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 0.5rem 1rem 1rem;
    text-align: center;
  }

  h3 {
    margin-top: 0.75rem;
    font-size: 1.25rem;
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .who p,
  .note {
    color: var(--color-text-secondary);
    font-size: 0.9375rem;
  }

  .note {
    padding: 1rem;
    text-align: center;
  }

  .parts {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    flex-wrap: wrap;
    gap: 0.375rem;
    padding: 0.5rem;
    background: var(--color-background);
  }

  .parts button {
    min-height: 2.25rem;
    padding: 0 0.875rem;
    border: 0;
    border-radius: 1.125rem;
    background: var(--color-chip);
    font-size: 0.875rem;
    font-weight: 500;
    cursor: pointer;
  }

  .parts button[aria-pressed='true'] {
    background: var(--color-primary-shade);
    color: #ffffff;
  }

  .grid {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 2px;
    padding: 0 0.5rem;
  }

  .files {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    padding: 0 0.75rem;
  }

  .wait {
    display: flex;
    justify-content: center;
    padding: 1.5rem;
  }
</style>
