<script lang="ts">
  import Sidebar from './Sidebar.svelte';
  import PanelResizer from './PanelResizer.svelte';
  import BottomTimelineStack from './BottomTimelineStack.svelte';
  import AppToolbar from './AppToolbar.svelte';
  import AppWorkspace from './AppWorkspace.svelte';
  import GraphRightInspector from './GraphRightInspector.svelte';
  import ShortcutsDialog from '../common/ShortcutsDialog.svelte';
  import FillDialog from '../pages/FillDialog.svelte';
  import ToCheckPanel from '../review/ToCheckPanel.svelte';
  import SceneDetails from '../editor/SceneDetails.svelte';
  import { PANEL } from '$lib/timelineTypes.js';
  import { timelineState, zoomToFit, zoomTo } from '$lib/stores/timeline.svelte.js';
  import { startAiStatusPolling } from '$lib/stores/aiStatus.svelte.js';
  import { bibleState } from '$lib/stores/bible.svelte.js';
  import { exportScript, saveProject, type ExportFormat } from '$lib/api.js';
  import { confirm } from '$lib/stores/confirmation.svelte.js';
  import { editorState } from '$lib/stores/editor.svelte.js';
  import { getCachedBibleGraphNodeListProjection } from '$lib/stores/bibleGraphNodeProjection.svelte.js';
  import { getCachedTimelineRenderProjection } from '$lib/stores/timelineRenderProjection.svelte.js';
  import {
    MAIN_SCRIPT_DOCUMENT_ID,
    getCachedScriptDocumentProjection,
  } from '$lib/stores/scriptDocumentProjection.svelte.js';
  import {
    pageActions,
    refreshPageMarks,
    savePages,
    setKnownNames,
    setScenesToCheck,
    syncPages,
  } from '$lib/pages/pageSession.svelte.js';
  import { fillState } from '$lib/stores/fillRun.svelte.js';
  import { sceneMarks } from '$lib/stores/toCheck.svelte.js';
  import { leaveProject } from '$lib/stores/projectSession.js';
  import {
    loadWorkspaceLayout,
    setPanel,
    setToCheck,
    workspaceLayout,
  } from '$lib/stores/workspaceLayout.svelte.js';
  import { onMount, tick } from 'svelte';
  import { registerShortcut, handleKeydown } from '$lib/stores/shortcuts.svelte.js';
  import { notify } from '$lib/stores/notifications.svelte.js';
  import {
    TIMELINE_KEYBOARD_STEP_MS,
    deleteSelectedTimelineNodeFromKeyboard,
    nudgeSelectedTimelineNode,
    resizeSelectedTimelineNodeEnd,
    resizeSelectedTimelineNodeStart,
    runTimelineShortcut,
    splitSelectedTimelineNodeAtPlayhead,
  } from '$lib/stores/timelineKeyboardCommands.js';
  import { workspaceModeState } from '$lib/stores/workspaceMode.svelte.js';

  $effect(() => {
    return startAiStatusPolling();
  });

  onMount(loadWorkspaceLayout);

  // The page editor follows the saved script and the timeline.
  $effect(() => {
    const script = getCachedScriptDocumentProjection({ document_id: MAIN_SCRIPT_DOCUMENT_ID });
    if (script && getCachedTimelineRenderProjection()) syncPages();
  });

  $effect(() => {
    void editorState.streamingNodeId;
    void editorState.streamingText;
    refreshPageMarks();
  });

  $effect(() => {
    const nodes = getCachedBibleGraphNodeListProjection()?.payload.nodes ?? [];
    const named = (schema: string) =>
      nodes
        .filter((node) => !node.system_owned && node.schema_key.includes(schema))
        .map((node) => node.name);
    setKnownNames({ characters: named('character'), locations: named('location') });
  });

  $effect(() => setScenesToCheck(new Set(Object.keys(sceneMarks()))));

  // Choosing something in the graph shows it, whatever was open before.
  $effect(() => {
    if (bibleState.graphSelection.kind !== 'none') workspaceLayout.toCheck = false;
  });

  // Opening the list by any control starts the keyboard at its top.
  $effect(() => {
    if (!workspaceLayout.toCheck) return;
    void tick().then(() => document.getElementById('to-check-title')?.focus());
  });

  // Register keyboard shortcuts.
  $effect(() => {
    const unsubs = [
      registerShortcut({
        key: 's',
        ctrl: true,
        description: 'Save',
        action: () => void handleSave(),
      }),
      registerShortcut({
        key: 'f',
        ctrl: true,
        description: 'Find and replace',
        action: () => {
          if (workspaceModeState.mode !== 'graph') pageActions.openFind();
        },
      }),
      registerShortcut({
        key: 'f',
        ctrl: true,
        shift: true,
        description: 'Focus on the page',
        action: () => {
          if (workspaceModeState.mode !== 'graph') workspaceLayout.focus = !workspaceLayout.focus;
        },
      }),
      registerShortcut({
        key: 'i',
        ctrl: true,
        description: 'Scene details and note',
        action: () => void openSceneNote(),
      }),
      registerShortcut({
        key: 'F8',
        description: 'What needs a decision',
        action: () => {
          setToCheck(!workspaceLayout.toCheck);
          if (!workspaceLayout.toCheck) pageActions.focus();
        },
      }),
      registerShortcut({
        key: 'F1',
        description: 'Keyboard shortcuts',
        action: () => (shortcutsOpen = true),
      }),
      registerShortcut({
        key: 'Delete',
        description: 'Delete selected node',
        skipInInput: true,
        action: () => {
          void runTimelineShortcut(() => deleteSelectedTimelineNodeFromKeyboard(), 'Delete failed');
        },
      }),
      registerShortcut({
        key: 'Enter',
        ctrl: true,
        description: 'Split selected node at playhead',
        skipInInput: true,
        action: () => {
          void runTimelineShortcut(() => splitSelectedTimelineNodeAtPlayhead(), 'Split failed');
        },
      }),
      registerShortcut({
        key: 'ArrowLeft',
        alt: true,
        description: 'Move selected node earlier',
        skipInInput: true,
        action: () => {
          void runTimelineShortcut(
            () => nudgeSelectedTimelineNode(-TIMELINE_KEYBOARD_STEP_MS),
            'Move failed',
          );
        },
      }),
      registerShortcut({
        key: 'ArrowRight',
        alt: true,
        description: 'Move selected node later',
        skipInInput: true,
        action: () => {
          void runTimelineShortcut(
            () => nudgeSelectedTimelineNode(TIMELINE_KEYBOARD_STEP_MS),
            'Move failed',
          );
        },
      }),
      registerShortcut({
        key: 'ArrowLeft',
        alt: true,
        shift: true,
        description: 'Resize selected node start',
        skipInInput: true,
        action: () => {
          void runTimelineShortcut(
            () => resizeSelectedTimelineNodeStart(-TIMELINE_KEYBOARD_STEP_MS),
            'Resize failed',
          );
        },
      }),
      registerShortcut({
        key: 'ArrowRight',
        alt: true,
        shift: true,
        description: 'Resize selected node end',
        skipInInput: true,
        action: () => {
          void runTimelineShortcut(
            () => resizeSelectedTimelineNodeEnd(TIMELINE_KEYBOARD_STEP_MS),
            'Resize failed',
          );
        },
      }),
      registerShortcut({
        key: '=',
        ctrl: true,
        description: 'Zoom in',
        action: () => {
          zoomTo(timelineState.zoom * 1.25);
        },
      }),
      registerShortcut({
        key: '-',
        ctrl: true,
        description: 'Zoom out',
        action: () => {
          zoomTo(timelineState.zoom / 1.25);
        },
      }),
      registerShortcut({
        key: '0',
        ctrl: true,
        description: 'Zoom to fit',
        action: () => {
          zoomToFit();
        },
      }),
      registerShortcut({
        key: 'e',
        ctrl: true,
        shift: true,
        description: 'Export PDF',
        action: () => void handleExport('pdf'),
      }),
    ];
    return () => unsubs.forEach((fn) => fn());
  });

  let shortcutsOpen = $state(false);
  let timelinePreferredHeight = $state<number>(PANEL.MIN_TIMELINE_HEIGHT_PX);
  let rightPanelWidth = $state<number>(PANEL.DEFAULT_RELATIONSHIP_WIDTH_PX);
  let windowHeight = $state(0);

  const workspaceMode = $derived(workspaceModeState.mode);
  const focus = $derived(workspaceLayout.focus && workspaceMode !== 'graph');
  const graphDetailOpen = $derived(
    bibleState.graphSelection.kind !== 'none' && workspaceMode !== 'script',
  );
  const rightPanelOpen = $derived(
    !focus && (workspaceLayout.toCheck || graphDetailOpen || workspaceLayout.details),
  );
  const maxTimelineHeight = $derived.by(() => {
    if (windowHeight <= 0) return Infinity;
    return Math.max(
      PANEL.MIN_TIMELINE_HEIGHT_PX,
      windowHeight - PANEL.MIN_UPPER_WORKSPACE_HEIGHT_PX - PANEL.RESIZER_HEIGHT_PX,
    );
  });
  const timelineHeight = $derived(
    Math.max(PANEL.MIN_TIMELINE_HEIGHT_PX, Math.min(timelinePreferredHeight, maxTimelineHeight)),
  );

  async function handleExport(format: ExportFormat) {
    try {
      if (!(await savePages())) {
        notify('error', 'Some scenes are not saved, so nothing was exported.', 8000);
        return;
      }
      const { path } = await exportScript(format);
      notify('success', `Exported to ${path}`, 10000);
    } catch (error) {
      notify('error', error instanceof Error ? error.message : 'The export failed.', 8000);
    }
  }

  async function handleSave() {
    try {
      if (!(await savePages())) throw new Error('Some scenes are not saved.');
      await saveProject();
      notify('success', 'Saved');
    } catch (error) {
      notify('error', error instanceof Error ? error.message : 'The project was not saved.');
    }
  }

  async function handleLeave() {
    const saved = await savePages();
    const leave =
      saved ||
      (await confirm({
        title: 'Leave without saving?',
        message: 'Some scenes could not be saved. Leaving deletes the changes in them.',
        action: 'Leave without saving',
      }));
    if (leave) leaveProject();
  }

  async function openSceneNote() {
    if (
      workspaceLayout.details &&
      !workspaceLayout.toCheck &&
      document.activeElement?.id.startsWith('notes-')
    ) {
      setPanel('details', false);
      pageActions.focus();
      return;
    }
    workspaceLayout.focus = false;
    setPanel('details', true);
    await tick();
    document.querySelector<HTMLElement>('.notes-input')?.focus();
  }

  function onkeydown(event: KeyboardEvent) {
    if (handleKeydown(event)) return;
    if (event.key === 'Escape' && focus && !event.defaultPrevented) workspaceLayout.focus = false;
  }
</script>

<svelte:window
  bind:innerHeight={windowHeight}
  {onkeydown}
  onblur={() => void savePages()}
  onbeforeunload={() => void savePages()}
/>

<div
  class="app-shell"
  class:with-timeline={workspaceLayout.timeline && !focus}
  style="
		--panel-resizer-height: {PANEL.RESIZER_HEIGHT_PX}px;
		{windowHeight > 0 ? `height: ${windowHeight}px;` : ''}
	"
>
  <div class="upper-section">
    {#if !focus}
      <AppToolbar
        onexport={(format) => void handleExport(format)}
        onleave={() => void handleLeave()}
        onshortcuts={() => (shortcutsOpen = true)}
      />
    {/if}
    <div class="columns">
      {#if workspaceLayout.sidebar && !focus}<Sidebar />{/if}
      <AppWorkspace {workspaceMode} />
      {#if rightPanelOpen}
        <PanelResizer
          orientation="vertical"
          min={PANEL.MIN_RELATIONSHIP_WIDTH_PX}
          max={PANEL.MAX_RELATIONSHIP_WIDTH_PX}
          bind:position={rightPanelWidth}
        />
        <aside
          class="right-panel"
          style="width: {rightPanelWidth}px"
          aria-label={workspaceLayout.toCheck
            ? 'To check'
            : graphDetailOpen
              ? 'Bible entry'
              : 'Scene details'}
        >
          {#if workspaceLayout.toCheck}<ToCheckPanel
            />{:else if graphDetailOpen}<GraphRightInspector />{:else}<SceneDetails />{/if}
        </aside>
      {/if}
    </div>
  </div>

  {#if workspaceLayout.timeline && !focus}
    <PanelResizer
      min={PANEL.MIN_TIMELINE_HEIGHT_PX}
      max={maxTimelineHeight}
      reverse={true}
      bind:position={timelinePreferredHeight}
    />
    <BottomTimelineStack {timelineHeight} />
  {/if}
</div>

{#if fillState.dialog}<FillDialog />{/if}
{#if shortcutsOpen}<ShortcutsDialog onclose={() => (shortcutsOpen = false)} />{/if}

<style>
  .app-shell {
    display: grid;
    grid-template-rows: minmax(0, 1fr);
    width: 100vw;
    height: 100vh;
    overflow: hidden;
  }

  .app-shell.with-timeline {
    grid-template-rows: minmax(0, 1fr) var(--panel-resizer-height) auto;
  }

  :global(.app-shell > .resizer) {
    height: var(--panel-resizer-height);
  }

  .upper-section {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  .columns {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .right-panel {
    display: flex;
    flex-direction: column;
    flex-shrink: 0;
    overflow: hidden;
    border-left: 1px solid var(--color-border-default);
    background: var(--color-bg-secondary);
  }
</style>
