<script lang="ts" module>
  export interface Tab<Id extends string = string> {
    id: Id;
    label: string;
    // Marks the tab with a dot: something in it needs the user.
    alert?: boolean;
  }

  export const tabId = (id: string) => `tab-${id}`;
</script>

<script lang="ts" generics="Id extends string">
  interface Props {
    tabs: Tab<Id>[];
    active: Id;
    label: string;
    // The id of the element that shows the active tab's content.
    panel: string;
    onchange: (id: Id) => void;
  }

  let { tabs, active, label, panel, onchange }: Props = $props();

  // The arrow keys move between tabs; Tab goes on to the content.
  function onkeydown(event: KeyboardEvent) {
    const at = tabs.findIndex((t) => t.id === active);
    const to = {
      ArrowRight: (at + 1) % tabs.length,
      ArrowLeft: (at - 1 + tabs.length) % tabs.length,
      Home: 0,
      End: tabs.length - 1,
    }[event.key];
    const next = to === undefined ? undefined : tabs[to];
    if (!next) return;
    event.preventDefault();
    onchange(next.id);
    document.getElementById(tabId(next.id))?.focus();
  }
</script>

<div class="tabs" role="tablist" aria-label={label}>
  {#each tabs as tab (tab.id)}
    <button
      type="button"
      role="tab"
      id={tabId(tab.id)}
      class="tab"
      aria-selected={tab.id === active}
      aria-controls={panel}
      tabindex={tab.id === active ? 0 : -1}
      onclick={() => onchange(tab.id)}
      {onkeydown}
    >
      <span class="name">
        {tab.label}
        {#if tab.alert}
          <span class="dot" aria-hidden="true"></span>
          <span class="visually-hidden">, needs attention</span>
        {/if}
      </span>
    </button>
  {/each}
</div>

<style>
  .tabs {
    display: flex;
    padding: 0 0.5rem;
    border-bottom: 1px solid var(--color-borders);
    background: var(--color-background);
  }

  .tab {
    display: flex;
    flex: 1 1 auto;
    justify-content: center;
    min-width: 0;
    height: 3rem;
    padding: 0;
    border: 0;
    border-radius: var(--radius-small) var(--radius-small) 0 0;
    background: transparent;
    color: var(--color-text-secondary);
    font-size: 0.9375rem;
    font-weight: 500;
    cursor: pointer;
    transition:
      background-color 0.15s var(--ease),
      color 0.15s var(--ease);
    -webkit-tap-highlight-color: transparent;
  }

  .tab:hover {
    background: var(--color-chat-hover);
  }

  .tab:focus-visible {
    outline: 2px solid var(--color-primary);
    outline-offset: -2px;
  }

  .tab[aria-selected='true'] {
    color: var(--color-primary);
  }

  .name {
    position: relative;
    display: flex;
    align-items: center;
    height: 100%;
    padding: 0 0.25rem;
  }

  .name::after {
    position: absolute;
    inset-inline: 0;
    bottom: 0;
    height: 3px;
    border-radius: 3px 3px 0 0;
    background: var(--color-primary);
    content: '';
    transform: scaleX(0);
    transition: transform 0.2s var(--ease-out);
  }

  .tab[aria-selected='true'] .name::after {
    transform: scaleX(1);
  }

  /* Five names have to fit the narrowest phones. */
  @media (max-width: 22rem) {
    .tabs {
      padding: 0 0.25rem;
    }

    .tab {
      font-size: 0.875rem;
    }
  }

  .dot {
    width: 0.4375rem;
    height: 0.4375rem;
    margin-inline-start: 0.375rem;
    border-radius: 50%;
    background: var(--color-error);
  }
</style>
