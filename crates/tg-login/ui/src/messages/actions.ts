// What the parts of a chat can ask of it.

import type { MenuAt } from '../components/Menu.svelte';
import type { BotButton, Message } from '../lib/telegram';

export interface Actions {
  /** Opens a chat by username or a person by id, at a message when one is given. */
  open: (who: string | number, message?: number) => void;
  jump: (id: number) => void;
  view: (message: Message) => void;
  menu: (message: Message, at: MenuAt) => void;
  react: (message: Message, emoji: string | null) => void;
  press: (message: Message, button: BotButton) => Promise<void>;
  vote: (message: Message, options: string[]) => Promise<void>;
  search: (text: string) => void;
  command: (text: string) => void;
}

export const REACTIONS = ['👍', '❤️', '🔥', '🎉', '😁', '😢', '🙏', '👎'];
