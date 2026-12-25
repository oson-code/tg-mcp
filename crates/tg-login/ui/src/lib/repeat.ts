// Repeats a request while the page is looked at. A hidden page asks for nothing, and asks at once
// when it is shown again.

import { ApiError } from './api';

/** Telegram asked to slow down. */
const LIMITED = 30_000;

export function repeat(every: number, task: () => Promise<void>): () => void {
  let timer = 0;
  let running = false;
  let stopped = false;

  async function run() {
    clearTimeout(timer);
    if (stopped || running || document.hidden) return;
    running = true;
    let wait = every;
    try {
      await task();
    } catch (err) {
      wait = err instanceof ApiError && err.status === 429 ? LIMITED : every * 3;
    }
    running = false;
    if (!stopped) timer = window.setTimeout(run, wait);
  }

  document.addEventListener('visibilitychange', run);
  timer = window.setTimeout(run, every);
  return () => {
    stopped = true;
    clearTimeout(timer);
    document.removeEventListener('visibilitychange', run);
  };
}
