<script lang="ts">
  import { fade } from 'svelte/transition';
  import ChevronLeft from '@lucide/svelte/icons/chevron-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import Download from '@lucide/svelte/icons/download';
  import X from '@lucide/svelte/icons/x';
  import { dayText, downloadLink, isFile, timeText, type Message } from '../lib/telegram';

  interface Props {
    // Every picture and video of the chat that is loaded, oldest first.
    messages: Message[];
    start: number;
    // Saving is turned off in the chat.
    locked: boolean;
    onclose: () => void;
  }

  let { messages, start, locked, onclose }: Props = $props();

  // svelte-ignore state_referenced_locally
  let id = $state(start);
  let layer = $state<HTMLDivElement>();
  const index = $derived(messages.findIndex((m) => m.id === id));
  const message = $derived(messages[index]);
  const media = $derived(message?.media);

  function step(by: number) {
    const next = messages[index + by];
    if (next) id = next.id;
  }

  $effect(() => {
    const before = document.activeElement;
    layer?.focus();
    return () => {
      if (before instanceof HTMLElement) before.focus({ preventScroll: true });
    };
  });

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') onclose();
    else if (event.key === 'ArrowLeft' && !(event.target instanceof HTMLVideoElement)) step(-1);
    else if (event.key === 'ArrowRight' && !(event.target instanceof HTMLVideoElement)) step(1);
    else if (event.key === 'Tab' && layer) {
      const all = [...layer.querySelectorAll<HTMLElement>('button, a, video')];
      const first = all[0];
      const last = all[all.length - 1];
      const now = document.activeElement;
      if (event.shiftKey && (now === first || now === layer)) last?.focus();
      else if (!event.shiftKey && now === last) first?.focus();
      else return;
    } else return;
    event.preventDefault();
    event.stopPropagation();
  }
</script>

<div
  class="viewer"
  role="dialog"
  aria-modal="true"
  aria-label="Media"
  tabindex="-1"
  bind:this={layer}
  transition:fade={{ duration: 150 }}
  {onkeydown}
>
  <header>
    <div class="who">
      <strong>{message?.from?.name ?? ''}</strong>
      {#if message}<span>{dayText(message.date)} at {timeText(message.date)}</span>{/if}
    </div>
    {#if media && !locked && !message?.protected}
      {@const src = media.kind === 'photo' ? media.full : isFile(media) ? media.src : ''}
      <a class="tool" href={downloadLink(src)} download aria-label="Download"><Download /></a>
    {/if}
    <button type="button" class="tool" aria-label="Close" onclick={onclose}><X /></button>
  </header>
  <!-- A press beside the picture closes it; Escape and the button do the same. -->
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div class="stage" onclick={(e) => e.target === e.currentTarget && onclose()}>
    {#key id}
      {#if media?.kind === 'photo'}
        <img
          src={media.full}
          alt={message?.text || 'Photo'}
          style:background-image="url('{media.src}')"
          style:aspect-ratio="{media.w} / {media.h}"
          width={media.w}
          height={media.h}
        />
      {:else if isFile(media)}
        <!-- svelte-ignore a11y_media_has_caption -->
        <video
          src={media.src}
          poster={media.thumb}
          controls
          autoplay
          playsinline
          loop={media.kind === 'gif'}
          aria-label={media.name}
        ></video>
      {/if}
    {/key}
    {#if index > 0}
      <button type="button" class="tool side left" aria-label="Previous" onclick={() => step(-1)}>
        <ChevronLeft size={32} />
      </button>
    {/if}
    {#if index < messages.length - 1}
      <button type="button" class="tool side right" aria-label="Next" onclick={() => step(1)}>
        <ChevronRight size={32} />
      </button>
    {/if}
  </div>
  {#if message?.text}<p class="caption">{message.text}</p>{/if}
</div>

<style>
  .viewer {
    position: fixed;
    inset: 0;
    z-index: 45;
    display: flex;
    flex-direction: column;
    outline: none;
    background: rgba(0, 0, 0, 0.92);
    color: #ffffff;
  }

  header {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 0.25rem;
    padding: 0.5rem 0.75rem;
  }

  .who {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    font-size: 0.875rem;
  }

  .who strong {
    overflow: hidden;
    font-weight: 500;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .who span {
    color: #b4b4b4;
  }

  .tool {
    display: flex;
    padding: 0.625rem;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: #ffffff;
    cursor: pointer;
  }

  .tool:hover {
    background: rgba(255, 255, 255, 0.14);
  }

  .tool:focus-visible {
    outline-color: #ffffff;
  }

  .stage {
    position: relative;
    display: flex;
    flex: 1;
    align-items: center;
    justify-content: center;
    min-height: 0;
    padding: 0 0.5rem 0.5rem;
  }

  img,
  video {
    max-width: 100%;
    max-height: 100%;
    object-fit: contain;
  }

  img {
    width: auto;
    height: auto;
    background-position: center;
    background-size: contain;
    background-repeat: no-repeat;
  }

  .side {
    position: absolute;
    top: calc(50% - 1.625rem);
    background: rgba(0, 0, 0, 0.45);
  }

  .left {
    left: 0.5rem;
  }

  .right {
    right: 0.5rem;
  }

  .caption {
    flex-shrink: 0;
    max-height: 25vh;
    padding: 0.5rem 1rem 1rem;
    overflow-y: auto;
    overflow-wrap: anywhere;
    text-align: center;
    white-space: pre-wrap;
  }
</style>
