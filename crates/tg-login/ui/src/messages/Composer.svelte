<script lang="ts" module>
  // What was typed and not sent, by account and chat, until the page is closed.
  const drafts = new Map<string, string>();

  /** Keeps text that could not be sent for the next time its chat is opened. */
  export function keepDraft(key: string, lost: string) {
    const typed = drafts.get(key);
    drafts.set(key, typed ? `${lost}\n${typed}` : lost);
  }

  const FACES =
    '😀 😂 🤣 😊 😍 😘 😉 😎 🤔 😐 😏 😢 😭 😡 😱 😴 🤗 🤝 👍 👎 👏 🙏 💪 👋 ✌️ 👌 ❤️ 💔 🔥 🎉 ✨ ⭐ 💯 ✅ ❌ ❓ ❗ ☕ 🍕 🎂 🌹 🌞 🌧️ 🚗 ✈️ 🏠 💻 📱 📎 📌 📅 ⏰ 💰 🎁 🎵 📷 👀 🤷 🙈 🚀'.split(
      ' ',
    );
</script>

<script lang="ts">
  import { onMount, tick } from 'svelte';
  import CheckMark from '@lucide/svelte/icons/check';
  import Paperclip from '@lucide/svelte/icons/paperclip';
  import Pencil from '@lucide/svelte/icons/pencil';
  import Reply from '@lucide/svelte/icons/reply';
  import Send from '@lucide/svelte/icons/send';
  import Smile from '@lucide/svelte/icons/smile';
  import X from '@lucide/svelte/icons/x';
  import Button from '../components/Button.svelte';
  import type { Message } from '../lib/telegram';

  interface Props {
    draftKey: string;
    media: boolean;
    placeholder: string;
    reply: Message | null;
    editing: Message | null;
    // Answers a bot offers in place of typing.
    keyboard: string[][] | null;
    onsend: (text: string) => void;
    onfiles: (files: File[], text: string) => void;
    oncancel: () => void;
    oneditlast: () => void;
  }

  let {
    draftKey,
    media,
    placeholder,
    reply,
    editing,
    keyboard,
    onsend,
    onfiles,
    oncancel,
    oneditlast,
  }: Props = $props();

  // svelte-ignore state_referenced_locally
  let text = $state(drafts.get(draftKey) ?? '');
  let area = $state<HTMLTextAreaElement>();
  let input = $state<HTMLInputElement>();
  let faces = $state(false);
  let showKeyboard = $state(true);
  let before = '';

  const touch = matchMedia('(pointer: coarse)');

  export function focus() {
    area?.focus({ preventScroll: true });
  }

  /** Puts text back that could not be sent. */
  export function restore(lost: string) {
    text = text ? `${lost}\n${text}` : lost;
    fit();
  }

  export function clear() {
    text = '';
    drafts.delete(draftKey);
    fit();
  }

  async function fit() {
    await tick();
    if (!area) return;
    area.style.height = 'auto';
    area.style.height = `${Math.min(area.scrollHeight, 200)}px`;
  }

  onMount(() => {
    fit();
    if (!touch.matches) focus();
  });

  $effect(() => {
    if (!editing) drafts.set(draftKey, text);
  });

  // The text of an edited message takes the place of the draft, which comes back after it.
  let edited: number | null = null;
  $effect(() => {
    const id = editing?.id ?? null;
    if (id === edited) return;
    if (edited === null) before = text;
    text = editing ? (editing.edit?.text ?? editing.text ?? '') : before;
    edited = id;
    fit();
    focus();
  });

  $effect(() => {
    if (reply) focus();
  });

  function send() {
    const ready = text.trim();
    if (!ready) return;
    onsend(ready);
    if (!editing) clear();
    faces = false;
    focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && (reply || editing || faces)) {
      event.preventDefault();
      event.stopPropagation();
      if (faces) faces = false;
      else oncancel();
    } else if (event.key === 'Enter' && !event.shiftKey && !event.isComposing && !touch.matches) {
      event.preventDefault();
      send();
    } else if (event.key === 'ArrowUp' && !text && !editing) {
      event.preventDefault();
      oneditlast();
    }
  }

  function onpaste(event: ClipboardEvent) {
    const files = [...(event.clipboardData?.files ?? [])];
    if (!files.length || !media) return;
    event.preventDefault();
    onfiles(files, text);
  }

  async function insert(face: string) {
    if (!area) return;
    const { selectionStart: from, selectionEnd: to } = area;
    text = text.slice(0, from) + face + text.slice(to);
    await fit();
    focus();
    area.setSelectionRange(from + face.length, from + face.length);
  }
</script>

<div class="composer">
  {#if reply || editing}
    {@const about = (editing ?? reply) as Message}
    <div class="about">
      <span class="about-icon">{#if editing}<Pencil size={20} />{:else}<Reply size={20} />{/if}</span>
      <span class="about-text">
        <strong>{editing ? 'Edit message' : `Reply to ${about.out ? 'yourself' : (about.from?.name ?? 'message')}`}</strong>
        {#if editing?.edit?.loses}
          <span class="loses">Saving removes formatting that cannot be edited here.</span>
        {:else}
          <span>{about.text || 'Media'}</span>
        {/if}
      </span>
      <Button variant="text" round aria-label="Cancel" onclick={oncancel}><X size={20} /></Button>
    </div>
  {/if}
  {#if faces}
    <div class="faces" role="group" aria-label="Emoji">
      {#each FACES as face (face)}
        <button type="button" onclick={() => insert(face)} aria-label={face}>{face}</button>
      {/each}
    </div>
  {/if}
  <div class="line">
    <Button
      variant="text"
      round
      aria-label="Emoji"
      aria-expanded={faces}
      onclick={() => (faces = !faces)}
    >
      <Smile size={24} />
    </Button>
    <textarea
      rows="1"
      maxlength="4096"
      aria-label={placeholder}
      {placeholder}
      bind:this={area}
      bind:value={text}
      oninput={fit}
      {onkeydown}
      {onpaste}
    ></textarea>
    {#if media && !editing}
      <Button variant="text" round aria-label="Attach files" onclick={() => input?.click()}>
        <Paperclip size={22} />
      </Button>
      <input
        class="visually-hidden"
        tabindex="-1"
        aria-hidden="true"
        type="file"
        multiple
        bind:this={input}
        onchange={(e) => {
          const files = [...(e.currentTarget.files ?? [])];
          e.currentTarget.value = '';
          if (files.length) onfiles(files, text);
        }}
      />
    {/if}
    <button type="button" class="send" disabled={!text.trim()} onclick={send} aria-label={editing ? 'Save' : 'Send'}>
      {#if editing}<CheckMark size={24} />{:else}<Send size={22} />{/if}
    </button>
  </div>
  {#if keyboard && !editing}
    <button
      type="button"
      class="keyboard-toggle"
      aria-expanded={showKeyboard}
      onclick={() => (showKeyboard = !showKeyboard)}
    >
      {showKeyboard ? 'Hide the answers' : 'Show the answers'}
    </button>
    {#if showKeyboard}
      <div class="keyboard" role="group" aria-label="Answers for the bot">
        {#each keyboard as row, i (i)}
          <div>
            {#each row as key, j (j)}
              <button type="button" onclick={() => onsend(key)}>{key}</button>
            {/each}
          </div>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .composer {
    flex-shrink: 0;
    padding: 0.375rem 0.5rem calc(0.375rem + env(safe-area-inset-bottom));
    border-top: 1px solid var(--color-borders);
    background: var(--color-background);
  }

  .line {
    display: flex;
    align-items: flex-end;
    gap: 0.25rem;
  }

  textarea {
    flex: 1;
    min-width: 0;
    max-height: 12.5rem;
    padding: 0.75rem 0.25rem;
    border: 0;
    outline: none;
    background: transparent;
    line-height: 1.5rem;
    resize: none;
  }

  textarea::placeholder {
    color: var(--color-text-secondary);
  }

  .send {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 3rem;
    height: 3rem;
    border: 0;
    border-radius: 50%;
    background: var(--color-primary);
    color: #ffffff;
    cursor: pointer;
    transition: opacity 0.15s var(--ease);
  }

  .send:disabled {
    background: transparent;
    color: var(--color-text-secondary);
    cursor: default;
  }

  .about {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0 0 0.25rem 0.875rem;
  }

  .about-icon {
    display: flex;
    color: var(--color-primary);
  }

  .about-text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    padding-inline-start: 0.5rem;
    border-inline-start: 2px solid var(--color-primary);
    font-size: 0.875rem;
  }

  .about-text strong {
    color: var(--color-primary);
    font-weight: 500;
  }

  .about-text strong,
  .about-text span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .about-text .loses {
    white-space: normal;
  }

  .faces {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(2.5rem, 1fr));
    max-height: 11rem;
    overflow-y: auto;
  }

  .faces button {
    height: 2.5rem;
    padding: 0;
    border: 0;
    border-radius: 0.5rem;
    background: transparent;
    font-size: 1.5rem;
    line-height: 1;
    cursor: pointer;
  }

  .faces button:hover {
    background: var(--color-chat-hover);
  }

  .keyboard-toggle {
    padding: 0.25rem 0.75rem;
    border: 0;
    border-radius: 0.375rem;
    background: transparent;
    color: var(--color-primary);
    font-size: 0.875rem;
    cursor: pointer;
  }

  .keyboard {
    display: flex;
    flex-direction: column;
    gap: 0.375rem;
    max-height: 14rem;
    padding: 0.25rem;
    overflow-y: auto;
  }

  .keyboard div {
    display: flex;
    gap: 0.375rem;
  }

  .keyboard button {
    flex: 1;
    min-width: 0;
    min-height: 2.5rem;
    padding: 0.25rem 0.5rem;
    border: 0;
    border-radius: 0.625rem;
    background: var(--color-chip);
    overflow-wrap: anywhere;
    cursor: pointer;
  }
</style>
