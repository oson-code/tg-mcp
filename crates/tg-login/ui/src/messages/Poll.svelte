<script lang="ts">
  import type { Media } from '../lib/telegram';

  interface Props {
    poll: Extract<Media, { kind: 'poll' }>;
    onvote: (options: string[]) => Promise<void>;
  }

  let { poll, onvote }: Props = $props();

  const voted = $derived(poll.answers.some((a) => a.chosen));
  const results = $derived(voted || poll.closed);
  const total = $derived(poll.total ?? 0);
  let picked = $state<string[]>([]);
  let busy = $state(false);

  async function send(options: string[]) {
    busy = true;
    await onvote(options);
    picked = [];
    busy = false;
  }

  function pick(option: string) {
    if (!poll.multiple) send([option]);
    else if (picked.includes(option)) picked = picked.filter((o) => o !== option);
    else picked = [...picked, option];
  }

  const share = (voters: number | null) => (total ? Math.round(((voters ?? 0) / total) * 100) : 0);
  const kind = $derived(
    `${poll.public ? '' : 'Anonymous '}${poll.quiz ? 'quiz' : 'poll'}`.replace(/^./, (c) =>
      c.toUpperCase(),
    ),
  );
</script>

<div class="poll">
  <p class="question">{poll.question}</p>
  <p class="about">{poll.closed ? 'Final results' : kind}</p>
  {#each poll.answers as answer (answer.option)}
    {#if results}
      <div class="result">
        <span class="part">{share(answer.voters)}%</span>
        <div class="bar-box">
          <span
            >{answer.text}{#if answer.chosen}<span class="mine">, your answer</span
              >{/if}{#if poll.quiz && answer.correct}<span class="mine">, correct</span>{/if}</span
          >
          <span class="bar" style:width="{Math.max(1, share(answer.voters))}%"></span>
        </div>
      </div>
    {:else}
      <button
        type="button"
        class="answer"
        role={poll.multiple ? 'checkbox' : 'radio'}
        aria-checked={picked.includes(answer.option)}
        disabled={busy}
        onclick={() => pick(answer.option)}
      >
        <span class="mark" class:square={poll.multiple} class:on={picked.includes(answer.option)}
        ></span>
        {answer.text}
      </button>
    {/if}
  {/each}
  <div class="foot">
    <span>{total === 1 ? '1 vote' : `${total.toLocaleString()} votes`}</span>
    {#if !results && poll.multiple}
      <button type="button" class="text" disabled={busy || !picked.length} onclick={() => send(picked)}>
        Vote
      </button>
    {:else if voted && !poll.closed && !poll.quiz}
      <button type="button" class="text" disabled={busy} onclick={() => send([])}>
        Take back
      </button>
    {/if}
  </div>
</div>

<style>
  .poll {
    width: 20rem;
    max-width: 100%;
  }

  .question {
    font-weight: 500;
    overflow-wrap: anywhere;
  }

  .about,
  .foot {
    color: var(--meta, var(--color-text-secondary));
    font-size: 0.8125rem;
  }

  .about {
    margin-bottom: 0.25rem;
  }

  .answer {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    width: 100%;
    min-height: 2.5rem;
    padding: 0.25rem 0;
    border: 0;
    background: transparent;
    text-align: start;
    cursor: pointer;
  }

  .mark {
    flex-shrink: 0;
    width: 1.25rem;
    height: 1.25rem;
    border: 2px solid var(--meta, var(--color-text-secondary));
    border-radius: 50%;
  }

  .square {
    border-radius: 0.3125rem;
  }

  .on {
    border-color: var(--link, var(--color-primary));
    background: var(--link, var(--color-primary));
    box-shadow: inset 0 0 0 0.1875rem var(--bubble);
  }

  .result {
    display: flex;
    gap: 0.625rem;
    padding: 0.3125rem 0;
  }

  .part {
    flex-shrink: 0;
    width: 2.5rem;
    font-weight: 500;
    font-size: 0.875rem;
    text-align: end;
  }

  .bar-box {
    display: flex;
    flex: 1;
    flex-direction: column;
    gap: 0.25rem;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .mine {
    color: var(--meta, var(--color-text-secondary));
    font-size: 0.8125rem;
  }

  .bar {
    height: 0.25rem;
    border-radius: 0.125rem;
    background: var(--link, var(--color-primary));
  }

  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 1.75rem;
  }

  .text {
    padding: 0.25rem 0.5rem;
    border: 0;
    border-radius: 0.375rem;
    background: transparent;
    color: var(--link, var(--color-primary));
    font-size: 0.875rem;
    font-weight: 500;
    cursor: pointer;
  }

  button:disabled {
    cursor: default;
    opacity: 0.5;
  }
</style>
