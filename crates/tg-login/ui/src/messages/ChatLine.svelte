<script lang="ts">
  import AtSign from '@lucide/svelte/icons/at-sign';
  import BadgeCheck from '@lucide/svelte/icons/badge-check';
  import BellOff from '@lucide/svelte/icons/bell-off';
  import CheckMark from '@lucide/svelte/icons/check';
  import CheckCheck from '@lucide/svelte/icons/check-check';
  import Pin from '@lucide/svelte/icons/pin';
  import { ripple } from '../lib/ripple';
  import { chatTitle, countText, exactTime, listTime, statusText, type Dialog } from '../lib/telegram';
  import ChatIcon from './ChatIcon.svelte';

  interface Props {
    chat: Dialog;
    active?: boolean;
    // Shown in place of the newest message, for search results.
    line?: { from: string | null; text: string; date: number } | null;
    onclick: () => void;
    onmenu?: (event: MouseEvent) => void;
  }

  let { chat, active = false, line = null, onclick, onmenu }: Props = $props();

  const shown = $derived(line ?? chat.last ?? null);
  const unread = $derived(line ? 0 : (chat.unread ?? 0));
</script>

<button
  type="button"
  class="line"
  class:active
  aria-current={active ? 'true' : undefined}
  {onclick}
  oncontextmenu={(event) => {
    if (!onmenu) return;
    event.preventDefault();
    onmenu(event);
  }}
  {@attach ripple()}
>
  <ChatIcon {chat} />
  <span class="text">
    <span class="top">
      <span class="title">{chatTitle(chat)}</span>
      {#if chat.verified}<BadgeCheck size={16} class="mark" aria-label="verified" />{/if}
      {#if chat.muted && !line}<BellOff size={14} class="quiet" aria-label="muted" />{/if}
      {#if shown}
        <span class="time">
          {#if !line && chat.last?.out && chat.kind !== 'saved'}
            {#if chat.last.id <= (chat.read_out ?? 0)}<CheckCheck size={16} class="tick" aria-label="read" />
            {:else}<CheckMark size={16} class="tick" aria-label="sent" />{/if}
          {/if}
          <time title={exactTime(shown.date)}>{listTime(shown.date)}</time>
        </span>
      {/if}
    </span>
    <span class="bottom">
      <span class="preview">
        {#if shown}
          {#if shown.from && (chat.kind === 'group' || shown.from === 'You' || line)}<span class="from">{shown.from}:</span>{/if}
          {shown.text}
        {:else if chat.locked}Login codes are not shown on a server
        {:else}{statusText(chat)}{/if}
      </span>
      {#if chat.mentions && !line}
        <span class="badge" aria-label="{chat.mentions} mentions"><AtSign size={14} /></span>
      {/if}
      {#if unread}
        <span class="badge" class:muted={chat.muted} aria-label="{unread} unread">{countText(unread)}</span>
      {:else if chat.marked && !line}
        <span class="badge" class:muted={chat.muted} aria-label="marked as unread"></span>
      {:else if chat.pinned && !line}
        <Pin size={16} class="quiet" aria-label="pinned" />
      {/if}
    </span>
  </span>
</button>

<style>
  .line {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    width: 100%;
    height: 4.5rem;
    padding: 0.5625rem 0.625rem;
    border: 0;
    border-radius: var(--radius-default);
    background: transparent;
    text-align: start;
    cursor: pointer;
    -webkit-tap-highlight-color: transparent;
  }

  .line:hover {
    background: var(--color-chat-hover);
  }

  .line:focus-visible {
    outline-offset: -2px;
  }

  .active,
  .active:hover {
    --color-background: var(--color-primary);
    --color-text-secondary: rgba(255, 255, 255, 0.86);

    background: var(--color-primary-shade);
    color: #ffffff;
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 0.125rem;
    min-width: 0;
  }

  .top,
  .bottom {
    display: flex;
    align-items: center;
    gap: 0.25rem;
    min-width: 0;
  }

  .title,
  .preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .title {
    font-weight: 500;
    line-height: 1.375rem;
  }

  .time {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.125rem;
    margin-inline-start: auto;
    padding-inline-start: 0.375rem;
    color: var(--color-text-secondary);
    font-size: 0.75rem;
  }

  .preview {
    flex: 1;
    color: var(--color-text-secondary);
    font-size: 0.9375rem;
    line-height: 1.375rem;
  }

  .from {
    color: var(--color-text);
  }

  .active .from {
    color: #ffffff;
  }

  .line :global(.quiet) {
    flex-shrink: 0;
    color: var(--color-text-secondary);
  }

  .line :global(.mark),
  .line :global(.tick) {
    flex-shrink: 0;
    color: var(--color-primary);
  }

  .active :global(.mark),
  .active :global(.tick) {
    color: #ffffff;
  }

  .badge {
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    min-width: 1.5rem;
    height: 1.5rem;
    padding: 0 0.4375rem;
    border-radius: 0.75rem;
    background: #2e8b3d;
    color: #ffffff;
    font-size: 0.8125rem;
    font-weight: 500;
  }

  .muted {
    background: #707579;
  }

  .active .badge {
    background: #ffffff;
    color: var(--color-primary-shade);
  }
</style>
