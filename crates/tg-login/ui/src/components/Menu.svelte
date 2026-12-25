<script lang="ts" module>
  import type { Component } from 'svelte';

  export interface MenuItem {
    label: string;
    icon?: Component<{ size?: number }>;
    danger?: boolean;
    href?: string;
    onclick?: () => void;
  }

  export interface MenuAt {
    x: number;
    y: number;
    // The element to go back to when the menu closes.
    from: HTMLElement | null;
  }

  /** The place of a menu opened by a click, a right click or a key. */
  export function menuAt(event: MouseEvent): MenuAt {
    const from = event.currentTarget instanceof HTMLElement ? event.currentTarget : null;
    if (event.clientX || event.clientY) return { x: event.clientX, y: event.clientY, from };
    const box = from?.getBoundingClientRect();
    return { x: (box?.left ?? 0) + 8, y: (box?.top ?? 0) + 8, from };
  }
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  import { scale } from 'svelte/transition';

  interface Props {
    at: MenuAt;
    items: MenuItem[];
    label: string;
    header?: Snippet;
    onclose: () => void;
  }

  let { at, items, label, header, onclose }: Props = $props();

  let menu = $state<HTMLDivElement>();
  let left = $state(0);
  let top = $state(0);

  // Kept inside the window, and on the side of the pointer that has room.
  $effect(() => {
    if (!menu) return;
    // Kept here: `at` is gone when the menu closes.
    const { from } = at;
    const { offsetWidth: w, offsetHeight: h } = menu;
    left = Math.max(8, Math.min(at.x, window.innerWidth - w - 8));
    top = at.y + h + 8 > window.innerHeight ? Math.max(8, at.y - h) : at.y;
    menu.querySelector<HTMLElement>('[role=menuitem]')?.focus({ preventScroll: true });
    return () => from?.focus({ preventScroll: true });
  });

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' || event.key === 'Tab') {
      event.preventDefault();
      event.stopPropagation();
      onclose();
      return;
    }
    const all = [...(menu?.querySelectorAll<HTMLElement>('button, a') ?? [])];
    const now = all.indexOf(document.activeElement as HTMLElement);
    const to = {
      ArrowDown: (now + 1) % all.length,
      ArrowUp: (now - 1 + all.length) % all.length,
      Home: 0,
      End: all.length - 1,
    }[event.key];
    if (to === undefined) return;
    event.preventDefault();
    all[to]?.focus();
  }
</script>

<svelte:window onresize={onclose} onblur={onclose} />

<div
  class="away"
  role="presentation"
  onpointerdown={onclose}
  oncontextmenu={(e) => {
    e.preventDefault();
    onclose();
  }}
></div>
<div
  class="menu"
  role="menu"
  tabindex="-1"
  aria-label={label}
  bind:this={menu}
  style:left="{left}px"
  style:top="{top}px"
  transition:scale={{ duration: 120, start: 0.92, opacity: 0 }}
  {onkeydown}
>
  {#if header}{@render header()}{/if}
  {#each items as item (item.label)}
    {#if item.href}
      <a role="menuitem" class="item" href={item.href} download onclick={onclose}>
        {#if item.icon}<item.icon size={20} />{/if}
        {item.label}
      </a>
    {:else}
      <button
        type="button"
        role="menuitem"
        class="item"
        class:danger={item.danger}
        onclick={() => {
          const act = item.onclick;
          onclose();
          act?.();
        }}
      >
        {#if item.icon}<item.icon size={20} />{/if}
        {item.label}
      </button>
    {/if}
  {/each}
</div>

<style>
  .away {
    position: fixed;
    inset: 0;
    z-index: 40;
  }

  .menu {
    position: fixed;
    z-index: 41;
    display: flex;
    flex-direction: column;
    min-width: 12rem;
    max-width: calc(100vw - 1rem);
    max-height: calc(100vh - 1rem);
    overflow-y: auto;
    padding: 0.25rem;
    border-radius: var(--radius-default);
    outline: none;
    background: var(--color-background);
    box-shadow: 0 0.25rem 1rem var(--color-shadow), 0 0 0 1px var(--color-borders);
    transform-origin: top left;
  }

  .item {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    gap: 1rem;
    min-height: 2.5rem;
    padding: 0.25rem 0.75rem;
    border: 0;
    border-radius: 0.5rem;
    background: transparent;
    color: var(--color-text);
    font-size: 0.9375rem;
    text-align: start;
    text-decoration: none;
    cursor: pointer;
  }

  .item :global(svg) {
    flex-shrink: 0;
    color: var(--color-text-secondary);
  }

  .item:hover,
  .item:focus-visible {
    outline: none;
    background: var(--color-chat-hover);
  }

  .danger,
  .danger :global(svg) {
    color: var(--color-error);
  }
</style>
