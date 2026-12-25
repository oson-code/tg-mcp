<script lang="ts">
  import { chatOfLink, richText, safeUrl, type Entity, type Node } from '../lib/telegram';

  interface Props {
    text: string;
    entities?: Entity[] | undefined;
    // Opens a chat by username, or a person by id.
    onmention: (who: string | number, message?: number) => void;
    onsearch?: (tag: string) => void;
    oncommand?: ((command: string) => void) | undefined;
  }

  let { text, entities, onmention, onsearch, oncommand }: Props = $props();

  const nodes = $derived(richText(text, entities));
  let shown = $state(false);

  function follow(event: MouseEvent, url: string) {
    // Links to public chats open here; with a modifier key they open as any other link.
    const chat = chatOfLink(url);
    if (!chat || event.ctrlKey || event.metaKey || event.shiftKey) return;
    event.preventDefault();
    onmention(chat.name, chat.id ?? undefined);
  }
</script>

{#snippet inner(node: Node)}
  {#if node.children.length}{@render list(node.children)}{:else}{node.text}{/if}
{/snippet}

{#snippet anchor(node: Node, href: string | null)}
  {#if href}
    <a
      {href}
      target="_blank"
      rel="noreferrer noopener"
      title={node.type === 'link' ? href : undefined}
      onclick={(e) => follow(e, href)}>{@render inner(node)}</a
    >
  {:else}{@render inner(node)}{/if}
{/snippet}

{#snippet action(node: Node, onclick: () => void)}
  <button type="button" class="link" {onclick}>{@render inner(node)}</button>
{/snippet}

{#snippet list(all: Node[])}
  {#each all as node, i (i)}
    {#if node.type === 'text'}{node.text}
    {:else if node.type === 'bold'}<strong>{@render inner(node)}</strong>
    {:else if node.type === 'italic'}<em>{@render inner(node)}</em>
    {:else if node.type === 'underline'}<u>{@render inner(node)}</u>
    {:else if node.type === 'strike'}<s>{@render inner(node)}</s>
    {:else if node.type === 'code'}<code>{@render inner(node)}</code>
    {:else if node.type === 'pre'}<pre>{@render inner(node)}</pre>
    {:else if node.type === 'quote'}<blockquote>{@render inner(node)}</blockquote>
    {:else if node.type === 'spoiler'}
      {#if shown}<span class="revealed">{@render inner(node)}</span>
      {:else}<button type="button" class="spoiler" aria-label="Show hidden text" onclick={() => (shown = true)}
          ><span aria-hidden="true">{node.text}</span></button
        >{/if}
    {:else if node.type === 'link'}{@render anchor(node, safeUrl(node.entity?.url ?? ''))}
    {:else if node.type === 'url'}{@render anchor(node, safeUrl(node.text))}
    {:else if node.type === 'email'}{@render anchor(node, `mailto:${node.text}`)}
    {:else if node.type === 'phone'}{@render anchor(node, `tel:${node.text.replace(/[^+\d]/g, '')}`)}
    {:else if node.type === 'mention'}{@render action(node, () => onmention(node.text.slice(1)))}
    {:else if node.type === 'user' && node.entity?.user}
      {@const id = node.entity.user}
      {@render action(node, () => onmention(id))}
    {:else if node.type === 'tag' && onsearch}{@render action(node, () => onsearch(node.text))}
    {:else if node.type === 'command' && oncommand}{@render action(node, () => oncommand(node.text))}
    {:else}{@render inner(node)}{/if}
  {/each}
{/snippet}

<span class="rich">{@render list(nodes)}</span>

<style>
  .rich {
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  .rich a,
  .link {
    color: var(--link, var(--color-primary));
  }

  .link {
    display: inline;
    padding: 0;
    border: 0;
    background: transparent;
    font: inherit;
    text-align: start;
    white-space: pre-wrap;
    cursor: pointer;
  }

  .link:hover {
    text-decoration: underline;
  }

  strong {
    font-weight: 500;
  }

  code,
  pre {
    border-radius: 0.375rem;
    background: var(--color-code);
    font-family: var(--font-mono);
    font-size: 0.875em;
  }

  code {
    padding: 0.1em 0.3em;
  }

  pre {
    margin: 0.25rem 0;
    padding: 0.5rem 0.625rem;
    overflow-x: auto;
    white-space: pre-wrap;
  }

  blockquote {
    margin: 0.25rem 0;
    padding: 0.125rem 0.625rem;
    border-inline-start: 3px solid var(--link, var(--color-primary));
    border-radius: 0.25rem;
    background: var(--color-code);
  }

  .spoiler {
    padding: 0 0.125rem;
    border: 0;
    border-radius: 0.25rem;
    background: var(--color-text-secondary);
    font: inherit;
    white-space: pre-wrap;
    cursor: pointer;
  }

  .spoiler span {
    visibility: hidden;
  }

  .revealed {
    border-radius: 0.25rem;
    background: var(--color-code);
  }
</style>
