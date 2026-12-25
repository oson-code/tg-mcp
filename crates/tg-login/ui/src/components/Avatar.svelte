<script lang="ts">
  import type { Snippet } from 'svelte';

  let {
    title,
    id = 0,
    size = 3.375,
    photo = null,
    icon,
  }: {
    title: string;
    id?: number;
    size?: number;
    photo?: string | null;
    icon?: Snippet;
  } = $props();

  // A picture that cannot be loaded leaves the initials.
  let broken = $state<string | null>(null);

  // The seven peer colours, picked from the id the way the Telegram apps do.
  const color = $derived((Math.abs(Number(id)) % 7) + 1);

  const initials = $derived.by(() => {
    const words = title
      .replace(/[^\p{L}\p{N}\s]/gu, '')
      .trim()
      .split(/\s+/)
      .filter(Boolean);
    const first = [...(words[0] ?? '')][0] ?? '';
    const second = words.length > 1 ? ([...(words[words.length - 1] ?? '')][0] ?? '') : '';
    return (first + second).toUpperCase();
  });
</script>

<span
  class="avatar"
  style:--size="{size}rem"
  style:background="var(--peer-{icon ? 6 : color})"
  aria-hidden="true"
>
  {#if icon}
    {@render icon()}
  {:else}
    {initials}
    {#if photo && photo !== broken}
      <img src={photo} alt="" loading="lazy" onerror={() => (broken = photo)} />
    {/if}
  {/if}
</span>

<style>
  .avatar {
    position: relative;
    display: inline-flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: var(--size);
    height: var(--size);
    border-radius: 50%;
    color: var(--color-white);
    font-size: calc(var(--size) * 0.4);
    font-weight: 500;
    line-height: 1;
    user-select: none;
  }

  img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    border-radius: 50%;
    object-fit: cover;
  }

  .avatar :global(svg) {
    width: 50%;
    height: 50%;
  }
</style>
