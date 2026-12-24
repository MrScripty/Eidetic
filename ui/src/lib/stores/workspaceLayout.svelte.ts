/** Which panels are open around the page. Kept between sessions. */
export const workspaceLayout = $state({
  sidebar: true,
  details: false,
  timeline: true,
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
  try {
    const { sidebar, details, timeline } = workspaceLayout;
    localStorage.setItem(STORAGE_KEY, JSON.stringify({ sidebar, details, timeline }));
  } catch {
    // The choice still holds until the app closes.
  }
}
