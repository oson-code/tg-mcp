<script lang="ts">
  import Download from '@lucide/svelte/icons/download';
  import File from '@lucide/svelte/icons/file';
  import MapPin from '@lucide/svelte/icons/map-pin';
  import Play from '@lucide/svelte/icons/play';
  import Avatar from '../components/Avatar.svelte';
  import {
    downloadLink,
    durationText,
    isFile,
    safeUrl,
    sizeText,
    type FileMedia,
    type Message,
    type Picture,
  } from '../lib/telegram';
  import type { Actions } from './actions';
  import Poll from './Poll.svelte';

  // `tile`: one of several pictures of an album, which are cut to squares.
  let { message, actions, tile = false }: { message: Message; actions: Actions; tile?: boolean } =
    $props();

  const media = $derived(message.media);
  let revealed = $state(false);
  const hidden = $derived(!!media && 'spoiler' in media && !!media.spoiler && !revealed);

  // The space is kept before the picture arrives, so the chat does not jump.
  const MOST = 400;
  function space(w = 0, h = 0, least = 120): string {
    if (tile) return 'width: 100%; aspect-ratio: 1';
    if (!w || !h) return `width: ${MOST * 0.7}px; aspect-ratio: 16 / 9`;
    const width = Math.max(least, Math.round(w * Math.min(1, MOST / w, MOST / h)));
    return `width: ${width}px; aspect-ratio: ${w} / ${Math.min(h, w * 2.5)}`;
  }

  function open() {
    if (hidden) revealed = true;
    else actions.view(message);
  }
</script>

{#snippet file(m: FileMedia)}
  <a class="file" href={downloadLink(m.src)} download={m.name} aria-label="Download {m.name}">
    <span class="file-icon">
      {#if m.thumb}<img src={m.thumb} alt="" loading="lazy" />{:else}<File size={22} />{/if}
      <span class="file-arrow"><Download size={20} /></span>
    </span>
    <span class="file-text">
      <span class="file-name">{m.name}</span>
      <span class="file-size">{sizeText(m.size)}</span>
    </span>
  </a>
{/snippet}

{#snippet picture(p: Picture, alt: string)}
  <img class="fill" class:hidden src={p.src} {alt} loading="lazy" decoding="async" />
{/snippet}

{#if !media}
  <!-- nothing to show -->
{:else if media.kind === 'photo'}
  <button
    type="button"
    class="visual"
    style={space(media.w, media.h)}
    aria-label={hidden ? 'Show hidden photo' : 'Open photo'}
    onclick={open}
  >
    {@render picture(media, '')}
  </button>
{:else if isFile(media)}
  {#if media.kind === 'video'}
    <button
      type="button"
      class="visual dark"
      style={space(media.w, media.h, 160)}
      aria-label={hidden ? 'Show hidden video' : 'Play video'}
      onclick={open}
    >
      {#if media.thumb}
        <img class="fill" class:hidden src={media.thumb} alt="" loading="lazy" />
      {/if}
      <span class="play"><Play size={28} fill="currentColor" /></span>
      <span class="badge">{durationText(media.duration ?? 0)}</span>
    </button>
  {:else if media.kind === 'gif'}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      class="gif"
      class:tile
      style={space(media.w, media.h)}
      src={media.src}
      poster={media.thumb}
      autoplay
      loop
      muted
      playsinline
      aria-label="GIF"
    ></video>
  {:else if media.kind === 'round'}
    <!-- svelte-ignore a11y_media_has_caption -->
    <video
      class="round"
      src={media.src}
      poster={media.thumb}
      preload="none"
      controls
      playsinline
      aria-label="Video message"
    ></video>
  {:else if media.kind === 'sticker'}
    {#if media.mime === 'video/webm'}
      <!-- svelte-ignore a11y_media_has_caption -->
      <video class="sticker" src={media.src} autoplay loop muted playsinline aria-label={media.alt}
      ></video>
    {:else if media.mime.startsWith('image/')}
      <img class="sticker" src={media.src} alt={media.alt ?? 'Sticker'} loading="lazy" />
    {:else if media.thumb}
      <img class="sticker" src={media.thumb} alt={media.alt ?? 'Sticker'} loading="lazy" />
    {:else}
      <span class="big">{media.alt ?? '🖼️'}</span>
    {/if}
  {:else if media.kind === 'voice' || media.kind === 'audio'}
    <div class="sound">
      {#if media.kind === 'audio'}
        <div class="song">
          <span class="file-name">{media.title ?? media.name}</span>
          {#if media.performer}<span class="file-size">{media.performer}</span>{/if}
        </div>
      {/if}
      <div class="player">
        <audio
          src={media.src}
          controls
          preload="none"
          aria-label={media.kind === 'voice' ? 'Voice message' : (media.title ?? media.name)}
        ></audio>
        <a
          class="save"
          href={downloadLink(media.src)}
          download={media.name}
          aria-label="Download {media.name}"><Download size={20} /></a
        >
      </div>
      <span class="file-size">{durationText(media.duration ?? 0)}, {sizeText(media.size)}</span>
    </div>
  {:else}
    {@render file(media)}
  {/if}
{:else if media.kind === 'page'}
  {@const href = safeUrl(media.url)}
  {#if href}
    <a class="page" {href} target="_blank" rel="noreferrer noopener">
      {#if media.site}<span class="site">{media.site}</span>{/if}
      {#if media.title}<strong>{media.title}</strong>{/if}
      {#if media.text}<span class="page-text">{media.text}</span>{/if}
      {#if media.photo}
        <img
          class="page-photo"
          style:aspect-ratio="{media.photo.w} / {media.photo.h}"
          src={media.photo.src}
          alt=""
          loading="lazy"
        />
      {/if}
    </a>
  {/if}
{:else if media.kind === 'place'}
  <a
    class="file"
    href="https://www.openstreetmap.org/?mlat={media.lat}&mlon={media.long}#map=16/{media.lat}/{media.long}"
    target="_blank"
    rel="noreferrer noopener"
  >
    <span class="file-icon"><MapPin size={22} /></span>
    <span class="file-text">
      <span class="file-name">{media.title}</span>
      <span class="file-size">{media.address || `${media.lat.toFixed(5)}, ${media.long.toFixed(5)}`}</span>
    </span>
  </a>
{:else if media.kind === 'contact'}
  <div class="file">
    <Avatar title={media.name} size={2.75} />
    <span class="file-text">
      <span class="file-name">{media.name || 'Contact'}</span>
      <a class="file-size" href="tel:{media.phone.replace(/[^+\d]/g, '')}">{media.phone}</a>
    </span>
  </div>
{:else if media.kind === 'dice'}
  <span class="big" title="Value {media.value}">{media.emoji}</span>
{:else if media.kind === 'poll'}
  <Poll poll={media} onvote={(options) => actions.vote(message, options)} />
{:else if media.kind === 'list'}
  <div class="todo">
    <strong>{media.title}</strong>
    <ul>
      {#each media.items as item, i (i)}
        <li class:done={item.done}>
          <span aria-hidden="true">{item.done ? '✅' : '⬜'}</span>
          <span>{item.text}<span class="visually-hidden">{item.done ? ', done' : ''}</span></span>
        </li>
      {/each}
    </ul>
  </div>
{:else if media.kind === 'other'}
  <p class="other">{media.text}</p>
{/if}

<style>
  .visual {
    position: relative;
    display: block;
    max-width: 100%;
    padding: 0;
    border: 0;
    border-radius: inherit;
    overflow: hidden;
    background: var(--color-code);
    cursor: pointer;
  }

  .visual:focus-visible {
    outline-offset: -3px;
  }

  .dark {
    background: #1c1c1c;
  }

  .fill {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .hidden {
    filter: blur(1.5rem);
    transform: scale(1.2);
  }

  .play {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 3.25rem;
    height: 3.25rem;
    margin: auto;
    padding-inline-start: 0.2rem;
    border-radius: 50%;
    background: rgba(0, 0, 0, 0.5);
    color: #ffffff;
  }

  .badge {
    position: absolute;
    top: 0.375rem;
    left: 0.375rem;
    padding: 0.0625rem 0.375rem;
    border-radius: 0.75rem;
    background: rgba(0, 0, 0, 0.5);
    color: #ffffff;
    font-size: 0.75rem;
  }

  .gif {
    display: block;
    max-width: 100%;
    border-radius: inherit;
    background: var(--color-code);
    object-fit: cover;
  }

  .round {
    display: block;
    width: 15rem;
    height: 15rem;
    border-radius: 50%;
    background: #1c1c1c;
    object-fit: cover;
  }

  .sticker {
    display: block;
    width: 11rem;
    max-width: 100%;
    height: 11rem;
    object-fit: contain;
  }

  .big {
    font-size: 4rem;
    line-height: 1.2;
  }

  .file {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    max-width: 100%;
    padding: 0.25rem 0;
    color: inherit;
    text-decoration: none;
  }

  .file-icon {
    position: relative;
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 2.75rem;
    height: 2.75rem;
    border-radius: 0.625rem;
    overflow: hidden;
    background: var(--link, var(--color-primary));
    color: var(--on-link, #ffffff);
  }

  .file-icon img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .file-arrow {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(0, 0, 0, 0.45);
    color: #ffffff;
    opacity: 0;
    transition: opacity 0.15s var(--ease);
  }

  .file:hover .file-arrow,
  .file:focus-visible .file-arrow {
    opacity: 1;
  }

  .file-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .file-name {
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .file-size {
    color: var(--meta, var(--color-text-secondary));
    font-size: 0.8125rem;
  }

  .sound {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    width: 19rem;
    max-width: 100%;
    padding: 0.25rem 0;
  }

  .song {
    display: flex;
    flex-direction: column;
  }

  .player {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }

  audio {
    flex: 1;
    min-width: 0;
    height: 2.5rem;
  }

  .save {
    display: flex;
    padding: 0.5rem;
    border-radius: 50%;
    color: var(--link, var(--color-primary));
  }

  .page {
    display: flex;
    flex-direction: column;
    gap: 0.125rem;
    max-width: 26rem;
    margin: 0.375rem 0 0.25rem;
    padding: 0.375rem 0.625rem;
    border-inline-start: 3px solid var(--link, var(--color-primary));
    border-radius: 0.375rem;
    background: var(--color-code);
    color: inherit;
    font-size: 0.875rem;
    overflow-wrap: anywhere;
    text-decoration: none;
  }

  .site {
    color: var(--link, var(--color-primary));
    font-weight: 500;
  }

  .page strong {
    font-weight: 500;
  }

  .page-text {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 4;
    line-clamp: 4;
  }

  .page-photo {
    width: 100%;
    max-height: 16rem;
    margin-top: 0.25rem;
    border-radius: 0.375rem;
    background: var(--color-code);
    object-fit: cover;
  }

  .todo strong {
    font-weight: 500;
  }

  .todo ul {
    margin: 0.375rem 0;
    padding: 0;
    list-style: none;
  }

  .todo li {
    display: flex;
    gap: 0.5rem;
    padding: 0.125rem 0;
  }

  .done {
    color: var(--meta, var(--color-text-secondary));
  }

  .other {
    font-style: italic;
  }
</style>
