export type SidebarTab = 'scenes' | 'arcs' | 'bible' | 'review' | 'refs' | 'ai';

/** Which panels are open around the page. Kept between sessions. */
export const workspaceLayout = $state({
  sidebar: true,
  details: false,
  timeline: true,
  /** What needs a decision, in the place of the scene details. Not kept. */
  toCheck: false,
  /** Which part of the sidebar is showing. Not kept. */
  sidebarTab: 'scenes' as SidebarTab,
  /** Only the page. Not kept, so the app never starts without its controls. */
  focus: false,
});

export type WorkspacePanel = 'sidebar' | 'details' | 'timeline';

const STORAGE_KEY = 'eidetic.workspace-layout';

export function loadWorkspaceLayout(): void {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}');
    if (typeof saved !== 'object' || saved === null) return;
    for (const panel of ['sidebar', 'details', 'timeline'] as const) {
      const value = (saved as Record<string, unknown>)[panel];
      if (typeof value === 'boolean') workspaceLayout[panel] = value;
    }
  } catch {
    // Unreadable preferences mean the defaults.
  }
}

export function setPanel(panel: WorkspacePanel, open: boolean): void {
  workspaceLayout[panel] = open;
  if (panel === 'details') workspaceLayout.toCheck = false;
  try {
    const { sidebar, details, timeline } = workspaceLayout;
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ sidebar, details, timeline }));
  } catch {
    // The choice still holds until the app closes.
  }
}

/** Open or close the list of what needs a decision, and start at its top. */
export function setToCheck(open: boolean): void {
  workspaceLayout.toCheck = open;
  if (open) workspaceLayout.focus = false;
}

export function openAiSettings(): void {
  workspaceLayout.focus = false;
  workspaceLayout.sidebarTab = 'ai';
  setPanel('sidebar', true);
}
