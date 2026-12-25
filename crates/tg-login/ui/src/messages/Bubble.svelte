<script lang="ts">
  import CheckMark from '@lucide/svelte/icons/check';
  import CheckCheck from '@lucide/svelte/icons/check-check';
  import Ellipsis from '@lucide/svelte/icons/ellipsis-vertical';
  import Pin from '@lucide/svelte/icons/pin';
  import Avatar from '../components/Avatar.svelte';
  import RadioMark from '../components/Check.svelte';
  import { menuAt } from '../components/Menu.svelte';
  import {
    countText,
    exactTime,
    isBigEmoji,
    isVisual,
    timeText,
    type Dialog,
    type Message,
  } from '../lib/telegram';
  import type { Actions } from './actions';
  import Media from './Media.svelte';
  import RichText from './RichText.svelte';

  interface Props {
    // One message, or the messages of an album.
    messages: Message[];
    chat: Dialog;
    // The first and the last of several messages in a row by one sender.
    first: boolean;
    last: boolean;
    actions: Actions;
    highlighted: boolean;
    selecting: boolean;
    selected: boolean;
    onselect: () => void;
  }

  let {
    messages,
    chat,
    first,
    last,
    actions,
    highlighted,
    selecting,
    selected,
    onselect,
  }: Props = $props();

  const lead = $derived(messages[0] as Message);
  // The text of an album is on one of its messages.
  const worded = $derived(messages.find((m) => m.text) ?? lead);
  const end = $derived(messages[messages.length - 1] as Message);
  const own = $derived(lead.out && chat.kind !== 'channel');
  const inGroup = $derived(chat.kind === 'group');
  const named = $derived(inGroup && !own && first && !!lead.from);
  const album = $derived(messages.length > 1 && messages.every((m) => isVisual(m.media)));
  const pictureOnly = $derived(isVisual(lead.media) && lead.media?.kind !== 'round');
  const bare = $derived(
    messages.length === 1 &&
      !lead.reply &&
      !lead.forwarded &&
      ((!lead.media && isBigEmoji(lead.text ?? '')) ||
        lead.media?.kind === 'sticker' ||
        lead.media?.kind === 'round' ||
        lead.media?.kind === 'dice'),
  );
  // The text of a picture is under it, that of a link above its preview.
  const textFirst = $derived(lead.media?.kind === 'page');
  const color = (id: number) => `var(--name-${(Math.abs(id) % 7) + 1})`;

  // Touch screens have no right click: a long press opens the menu.
  let press = 0;
  function onpointerdown(event: PointerEvent) {
    if (event.pointerType !== 'touch' || selecting) return;
    const at = menuAt(event);
    press = window.setTimeout(() => actions.menu(worded, at), 450);
  }
  const release = () => clearTimeout(press);
</script>

{#snippet text()}
  {#if worded.text}
    <span class="words" class:emoji={bare}>
      <RichText
        text={worded.text}
        entities={worded.entities}
        onmention={actions.open}
        onsearch={actions.search}
        oncommand={chat.send ? actions.command : undefined}
      />
    </span>
  {/if}
{/snippet}

{#snippet meta()}
  <span class="meta" class:over={(pictureOnly || bare) && !worded.text}>
    {#if messages.some((m) => m.pinned)}<Pin size={12} /><span class="visually-hidden">pinned</span>{/if}
    {#if end.views !== undefined}<span title="Views">{countText(end.views)} views</span>{/if}
    {#if end.author}<span>{end.author}</span>{/if}
    {#if messages.some((m) => m.edited)}<span>edited</span>{/if}
    <time title={exactTime(end.date)} datetime={new Date(end.date * 1000).toISOString()}
      >{timeText(end.date)}</time
    >
    {#if own && chat.kind !== 'saved'}
      {#if end.id <= (chat.read_out ?? 0)}
        <CheckCheck size={15} /><span class="visually-hidden">read</span>
      {:else}
        <CheckMark size={15} /><span class="visually-hidden">sent</span>
      {/if}
    {/if}
  </span>
{/snippet}

<!-- The menu is also a button of its own, so the row needs no role. -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="row"
  class:own
  class:first
  class:highlighted
  class:selecting
  data-id={end.id}
  data-first={lead.id}
  oncontextmenu={(event) => {
    // Links and selected text keep the menu of the browser.
    const target = event.target as Element;
    if (selecting || target.closest('a, audio, video') || getSelection()?.toString()) return;
    event.preventDefault();
    release();
    actions.menu(worded, menuAt(event));
  }}
  {onpointerdown}
  onpointermove={release}
  onpointerup={release}
  onpointercancel={release}
>
  {#if selecting}
    <button
      type="button"
      class="select"
      role="checkbox"
      aria-checked={selected}
      aria-label="Select message {timeText(end.date)}"
      onclick={onselect}
    >
      <RadioMark checked={selected} />
    </button>
  {/if}
  {#if inGroup && !own}
    <span class="side">
      {#if last && lead.from}
        {@const from = lead.from}
        <button
          type="button"
          class="face"
          aria-label="Open {from.name}"
          onclick={() => actions.open(from.id)}
        >
          <Avatar title={from.name} id={from.id} photo={from.photo} size={2.125} />
        </button>
      {/if}
    </span>
  {/if}
  <div class="stack">
    <div class="bubble" class:bare class:tail={last && !bare} class:picture={pictureOnly || album}>
      {#if named && lead.from}
        <p class="name" style:color={color(lead.from.id)}>{lead.from.name}</p>
      {/if}
      {#if lead.forwarded}
        <p class="forwarded">Forwarded from <strong>{lead.forwarded}</strong></p>
      {/if}
      {#if lead.via}<p class="forwarded">via {lead.via}</p>{/if}
      {#if lead.reply}
        {@const reply = lead.reply}
        <button
          type="button"
          class="reply"
          disabled={!reply.id}
          onclick={() => reply.id && actions.jump(reply.id)}
        >
          <strong>{reply.name ?? 'Message'}</strong>
          <span>{reply.text || 'Deleted message'}</span>
        </button>
      {/if}
      {#if textFirst}<div class="body">{@render text()}</div>{/if}
      {#if album}
        <div class="album" class:odd={messages.length % 2 === 1}>
          {#each messages as m (m.id)}<Media message={m} {actions} tile />{/each}
        </div>
      {:else}
        {#each messages as m (m.id)}
          {#if m.media}
            <div class="media"><Media message={m} {actions} /></div>
          {/if}
        {/each}
      {/if}
      {#if textFirst || !worded.text}
        {@render meta()}
      {:else}
        <div class="body">{@render text()}{@render meta()}</div>
      {/if}
      {#if messages.some((m) => m.reactions?.length)}
        {@const reacted = messages.find((m) => m.reactions?.length) as Message}
        <div class="reactions">
          {#each reacted.reactions ?? [] as r, i (i)}
            <button
              type="button"
              class="reaction"
              class:mine={r.mine}
              disabled={!r.emoji || r.emoji === '⭐'}
              aria-pressed={r.mine}
              aria-label="{r.emoji ?? 'Custom reaction'}, {r.count}"
              onclick={() => actions.react(reacted, r.mine ? null : r.emoji)}
            >
              {r.emoji ?? '🧩'} <span>{countText(r.count)}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
    {#if lead.buttons}
      <div class="buttons">
        {#each lead.buttons as line, i (i)}
          <div class="buttons-line">
            {#each line as button, j (j)}
              <button
                type="button"
                class="bot"
                disabled={button.app}
                title={button.app ? 'Only in the Telegram app' : undefined}
                onclick={() => actions.press(lead, button)}
              >
                {button.text}
              </button>
            {/each}
          </div>
        {/each}
      </div>
    {/if}
  </div>
  {#if !selecting}
    <button
      type="button"
      class="more"
      aria-label="Actions for the message of {timeText(end.date)}"
      aria-haspopup="menu"
      onclick={(event) => actions.menu(worded, menuAt(event))}
    >
      <Ellipsis size={18} />
    </button>
  {/if}
</div>

<style>
  .row {
    --bubble: var(--color-bubble);
    --link: var(--color-primary);
    --meta: var(--color-text-secondary);

    display: flex;
    align-items: flex-end;
    gap: 0.375rem;
    padding: 0.0625rem 0.75rem;
    scroll-margin: 6rem;
  }

  .row.first {
    padding-top: 0.375rem;
  }

  .own {
    --bubble: var(--color-own);
    --link: var(--color-own-accent);
    --meta: var(--color-own-accent);
    --on-link: var(--color-own);

    flex-direction: row-reverse;
  }

  .selecting .stack {
    pointer-events: none;
  }

  .select {
    display: flex;
    align-self: center;
    margin-inline-end: auto;
    padding: 0.5rem;
    border: 0;
    border-radius: 50%;
    background: transparent;
    cursor: pointer;
  }

  .row.selecting:not(.own) .select {
    margin-inline-end: 0;
  }

  .highlighted {
    animation: highlight 1.6s var(--ease);
  }

  @keyframes highlight {
    0%,
    60% {
      background: var(--color-primary-tint);
      box-shadow: inset 0 0 0 100vmax rgba(51, 144, 236, 0.18);
    }
  }

  .side {
    flex-shrink: 0;
    width: 2.125rem;
  }

  .face {
    display: block;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    cursor: pointer;
  }

  .stack {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    min-width: 0;
    max-width: min(30rem, calc(100% - 3.5rem));
  }

  .bubble {
    position: relative;
    max-width: 100%;
    padding: 0.3125rem 0.625rem 0.375rem;
    border-radius: 0.9375rem;
    background: var(--bubble);
    box-shadow: 0 1px 2px var(--color-shadow);
    font-size: 0.9375rem;
  }

  .tail {
    border-end-start-radius: 0.25rem;
  }

  .own .tail {
    border-end-start-radius: 0.9375rem;
    border-end-end-radius: 0.25rem;
  }

  .bare {
    padding: 0;
    background: transparent;
    box-shadow: none;
  }

  .picture {
    padding: 0;
    overflow: hidden;
  }

  .picture > .name,
  .picture > .forwarded,
  .picture > .body,
  .picture > .reactions {
    padding-inline: 0.625rem;
  }

  .picture > .name,
  .picture > .forwarded:first-child {
    padding-top: 0.3125rem;
  }

  .picture > .body {
    padding-block: 0.375rem;
  }

  .picture > .reply {
    margin: 0.375rem 0.625rem;
    width: calc(100% - 1.25rem);
  }

  .name {
    font-size: 0.875rem;
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .forwarded {
    color: var(--link);
    font-size: 0.875rem;
    overflow-wrap: anywhere;
  }

  .forwarded strong {
    font-weight: 500;
  }

  .reply {
    display: flex;
    flex-direction: column;
    width: 100%;
    margin: 0.1875rem 0;
    padding: 0.1875rem 0.5rem;
    border: 0;
    border-inline-start: 3px solid var(--link);
    border-radius: 0.375rem;
    background: var(--color-code);
    font-size: 0.875rem;
    text-align: start;
    cursor: pointer;
  }

  .reply:disabled {
    cursor: default;
  }

  .reply strong {
    color: var(--link);
    font-weight: 500;
  }

  .reply strong,
  .reply span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* Keeps the time, which floats, inside the bubble. */
  .body {
    display: flow-root;
  }

  .emoji {
    font-size: 3rem;
    line-height: 1.2;
  }

  .media {
    border-radius: inherit;
  }

  .album {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 2px;
    width: 26rem;
    max-width: 100%;
  }

  .odd > :global(:first-child) {
    grid-column: span 2;
  }

  .meta {
    display: flex;
    float: inline-end;
    align-items: center;
    justify-content: flex-end;
    gap: 0.25rem;
    margin: 0.4375rem 0 -0.1875rem 0.75rem;
    color: var(--meta);
    font-size: 0.75rem;
    line-height: 1rem;
    white-space: nowrap;
    user-select: none;
  }

  .bubble > .meta {
    float: none;
    margin: 0.125rem 0 -0.125rem;
  }

  .bubble > .meta.over {
    position: absolute;
    right: 0.375rem;
    bottom: 0.5rem;
    margin: 0;
    padding: 0.0625rem 0.4375rem;
    border-radius: 0.75rem;
    background: rgba(0, 0, 0, 0.5);
    color: #ffffff;
  }

  .body .meta.over {
    color: var(--color-text);
  }

  .reactions {
    display: flex;
    flex-wrap: wrap;
    gap: 0.25rem;
    clear: both;
    padding: 0.25rem 0 0.125rem;
  }

  .reaction {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
    min-height: 1.75rem;
    padding: 0 0.5rem;
    border: 0;
    border-radius: 1rem;
    background: var(--color-code);
    font-size: 0.875rem;
    cursor: pointer;
  }

  .reaction.mine {
    background: var(--link);
    color: var(--on-link, #ffffff);
  }

  .reaction:disabled {
    cursor: default;
  }

  .buttons {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .buttons-line {
    display: flex;
    gap: 0.25rem;
  }

  .bot {
    flex: 1;
    min-width: 0;
    min-height: 2.25rem;
    padding: 0.25rem 0.5rem;
    border: 0;
    border-radius: 0.625rem;
    background: var(--color-service);
    color: #ffffff;
    font-size: 0.875rem;
    font-weight: 500;
    overflow-wrap: anywhere;
    cursor: pointer;
  }

  .bot:disabled {
    cursor: default;
    opacity: 0.6;
  }

  .more {
    display: flex;
    flex-shrink: 0;
    align-self: center;
    padding: 0.375rem;
    border: 0;
    border-radius: 50%;
    background: var(--color-service);
    color: #ffffff;
    opacity: 0;
    cursor: pointer;
    transition: opacity 0.12s var(--ease);
  }

  .row:hover .more,
  .more:focus-visible {
    opacity: 1;
  }

  /* On a touch screen a long press does the same, and the space is needed. */
  @media (hover: none) {
    .more:not(:focus-visible) {
      position: absolute;
      pointer-events: none;
    }

    .stack {
      max-width: min(30rem, calc(100% - 2.75rem));
    }
  }
</style>
