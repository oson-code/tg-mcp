<script lang="ts">
  import Bookmark from '@lucide/svelte/icons/bookmark';
  import Avatar from '../components/Avatar.svelte';
  import { isOnline, type Dialog } from '../lib/telegram';

  let { chat, size = 3.375 }: { chat: Dialog; size?: number } = $props();
</script>

<span class="icon">
  {#if chat.kind === 'saved'}
    <Avatar title="Saved Messages" {size}>
      {#snippet icon()}<Bookmark />{/snippet}
    </Avatar>
  {:else}
    <Avatar title={chat.title} id={chat.id} photo={chat.photo} {size} />
    {#if isOnline(chat)}<span class="online"></span>{/if}
  {/if}
</span>

<style>
  .icon {
    position: relative;
    display: flex;
    flex-shrink: 0;
  }

  .online {
    position: absolute;
    right: 0;
    bottom: 0;
    width: 0.875rem;
    height: 0.875rem;
    border: 2px solid var(--color-background);
    border-radius: 50%;
    background: var(--color-green);
  }
</style>
