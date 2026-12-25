<script lang="ts">
  import { onDestroy } from 'svelte';
  import File from '@lucide/svelte/icons/file';
  import Plus from '@lucide/svelte/icons/plus';
  import X from '@lucide/svelte/icons/x';
  import Button from '../components/Button.svelte';
  import RadioMark from '../components/Check.svelte';
  import ListItem from '../components/ListItem.svelte';
  import Modal from '../components/Modal.svelte';
  import { ApiError, upload } from '../lib/api';
  import { ask, sizeText, type Dialog } from '../lib/telegram';
  import { choose, release, type Chosen } from './files';

  interface Props {
    label: string;
    chat: Dialog;
    chosen: Chosen[];
    caption: string;
    replyTo: number | null;
    onclose: () => void;
    onsent: () => void;
  }

  let { label, chat, chosen = $bindable(), caption = $bindable(), replyTo, onclose, onsent }: Props =
    $props();

  let asFiles = $state(false);
  let sending = $state(false);
  let error = $state('');
  let progress = $state<Record<number, number>>({});
  // Files that arrived stay there when a later one fails.
  const uploaded = new Map<number, string>();
  let stop: AbortController | null = null;
  let input = $state<HTMLInputElement>();

  const pictures = $derived(chosen.some((c) => c.as !== 'file' && c.as !== 'audio'));
  const title = $derived(chosen.length === 1 ? 'Send file' : `Send ${chosen.length} files`);

  function close() {
    stop?.abort();
    onclose();
  }

  onDestroy(() => {
    stop?.abort();
    release(chosen);
  });

  function drop(key: number) {
    release(chosen.filter((c) => c.key === key));
    chosen = chosen.filter((c) => c.key !== key);
    if (!chosen.length) close();
  }

  async function add(files: FileList | null) {
    if (files?.length) chosen = [...chosen, ...(await choose(files))].slice(0, 50);
  }

  async function send() {
    sending = true;
    error = '';
    const { signal } = (stop = new AbortController());
    // Another chat may be opened while the files are on their way; they belong to this one.
    const [account, to, answers] = [label, chat, replyTo];
    try {
      for (const c of chosen) {
        if (uploaded.has(c.key)) continue;
        progress[c.key] = 0;
        const id = await upload(c.file, account, (part) => (progress[c.key] = part), signal);
        uploaded.set(c.key, id);
        progress[c.key] = 1;
      }
      if (signal.aborted) return;
      await ask(account, to, 'send_media', {
        text: caption,
        reply_to: answers,
        items: chosen.map((c) => ({
          upload: uploaded.get(c.key),
          as: asFiles ? 'file' : c.as,
          w: c.w,
          h: c.h,
          duration: c.duration,
        })),
      });
      if (!signal.aborted) onsent();
    } catch (err) {
      // The server no longer has the files, so the next try uploads them again.
      if (err instanceof ApiError && err.status === 409) uploaded.clear();
      if (!signal.aborted) error = (err as Error).message;
      sending = false;
    }
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Enter' || event.shiftKey || event.isComposing || sending) return;
    if (matchMedia('(pointer: coarse)').matches) return;
    event.preventDefault();
    send();
  }
</script>

<Modal open {title} onclose={close}>
  <ul class="files">
    {#each chosen as c (c.key)}
      <li>
        <span class="picture">
          {#if c.preview && c.as === 'video'}
            <!-- svelte-ignore a11y_media_has_caption -->
            <video src={c.preview} muted preload="metadata"></video>
          {:else if c.preview}<img src={c.preview} alt="" />
          {:else}<File size={22} />{/if}
        </span>
        <span class="text">
          <span class="name">{c.file.name}</span>
          <span class="size">
            {#if sending && (progress[c.key] ?? 0) < 1}
              {Math.round((progress[c.key] ?? 0) * 100)}% of {sizeText(c.file.size)}
            {:else}{sizeText(c.file.size)}{/if}
          </span>
          {#if sending}
            <progress max="1" value={progress[c.key] ?? 0} aria-label="Upload of {c.file.name}"
            ></progress>
          {/if}
        </span>
        {#if !sending}
          <Button variant="text" round aria-label="Leave out {c.file.name}" onclick={() => drop(c.key)}>
            <X size={20} />
          </Button>
        {/if}
      </li>
    {/each}
  </ul>
  {#if !sending}
    <ListItem primary title="Add more files" onclick={() => input?.click()}>
      {#snippet icon()}<Plus />{/snippet}
    </ListItem>
    {#if pictures}
      <ListItem
        role="checkbox"
        checked={asFiles}
        title="Send as files"
        subtitle="Without making pictures smaller"
        onclick={() => (asFiles = !asFiles)}
      >
        {#snippet icon()}<RadioMark checked={asFiles} />{/snippet}
      </ListItem>
    {/if}
  {/if}
  <input
    class="visually-hidden"
    tabindex="-1"
    aria-hidden="true"
    type="file"
    multiple
    bind:this={input}
    onchange={(e) => {
      add(e.currentTarget.files);
      e.currentTarget.value = '';
    }}
  />
  <label class="caption">
    <span class="visually-hidden">Caption</span>
    <textarea
      rows="2"
      data-autofocus
      maxlength="4096"
      placeholder="Add a caption…"
      disabled={sending}
      bind:value={caption}
      {onkeydown}
    ></textarea>
  </label>
  {#if error}<p class="error" role="alert">{error}</p>{/if}
  {#snippet footer()}
    <Button variant="text" size="small" onclick={close}>Cancel</Button>
    <Button size="small" loading={sending} onclick={send}>Send</Button>
  {/snippet}
</Modal>

<style>
  .files {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  li {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    padding: 0.375rem 0.5rem;
  }

  .picture {
    display: flex;
    flex-shrink: 0;
    align-items: center;
    justify-content: center;
    width: 3rem;
    height: 3rem;
    border-radius: 0.5rem;
    overflow: hidden;
    background: var(--color-primary);
    color: #ffffff;
  }

  .picture img,
  .picture video {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .text {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .size {
    color: var(--color-text-secondary);
    font-size: 0.8125rem;
  }

  progress {
    width: 100%;
    height: 0.25rem;
    margin-top: 0.25rem;
    accent-color: var(--color-primary);
  }

  .caption {
    display: block;
    padding: 0.5rem 0.5rem 0;
  }

  textarea {
    display: block;
    width: 100%;
    padding: 0.625rem 0.75rem;
    border: 1px solid var(--color-borders-input);
    border-radius: var(--radius-default);
    background: transparent;
    resize: vertical;
  }

  textarea:focus {
    outline: 2px solid var(--color-primary);
    outline-offset: -1px;
  }

  .error {
    padding: 0.5rem 0.75rem 0;
    color: var(--color-error);
    font-size: 0.875rem;
  }
</style>
