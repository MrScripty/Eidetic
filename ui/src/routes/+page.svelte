<script lang="ts">
  import { onMount } from 'svelte';
  import ConfirmDialog from '$lib/components/common/ConfirmDialog.svelte';
  import AppShell from '$lib/components/layout/AppShell.svelte';
  import SplashScreen from '$lib/components/layout/SplashScreen.svelte';
  import ToastContainer from '$lib/components/layout/ToastContainer.svelte';
  import { projectState } from '$lib/stores/project.svelte.js';
  import { createServerEventClient } from '$lib/serverEventClient.js';
  import { setupServerEventHandlers } from '$lib/stores/serverEventHandlers.js';

  onMount(() => {
    const events = createServerEventClient();
    events.connect();
    const teardownHandlers = setupServerEventHandlers(events);
    return () => {
      teardownHandlers();
      events.disconnect();
    };
  });
</script>

<svelte:head>
  <title>Eidetic</title>
</svelte:head>

{#if projectState.current}
  <AppShell />
{:else}
  <SplashScreen />
{/if}
<ConfirmDialog />
<ToastContainer />
