import type { FillPreview, FillRequest, FillRun } from './fillTypes.js';
import type { AiConfig, AiStatus, ModelListResponse } from './aiTypes.js';
import type { ChildPlan } from './childPlanningTypes.js';
import { invokeDesktop } from './desktopTransport.js';
import type { Project, ReferenceDocument, ReferenceType } from './projectTypes.js';
import type { ScriptBlockKind, ScriptElement, ScriptLayout } from './scriptTypes.js';

// --- Project ---

export function createProject(name: string, template: string): Promise<Project> {
  return invokeDesktop<Project>('project_create', { name, template });
}

export function getProject(): Promise<Project> {
  return invokeDesktop<Project>('project_get');
}

export function updateProject(updates: { name?: string; premise?: string }): Promise<Project> {
  return invokeDesktop<Project>('project_update', updates);
}

// --- References ---

function referenceTypeToWireValue(docType: ReferenceType): string {
  return typeof docType === 'string' ? docType : docType.Custom;
}

export function listReferences(): Promise<ReferenceDocument[]> {
  return invokeDesktop<ReferenceDocument[]>('reference_list');
}

export function uploadReference(
  name: string,
  content: string,
  docType: ReferenceType,
): Promise<ReferenceDocument> {
  const doc_type = referenceTypeToWireValue(docType);
  return invokeDesktop<ReferenceDocument>('reference_upload', {
    request: { name, content, doc_type },
  });
}

export function deleteReference(id: string): Promise<{ deleted: boolean }> {
  return invokeDesktop<{ deleted: boolean }>('reference_delete', { id });
}

// --- AI ---

export function generateContent(
  nodeId: string,
  storyTimeMs?: number,
): Promise<{ status: string; node_id: string }> {
  return invokeDesktop<{ status: string; node_id: string }>('ai_generate_content', {
    request: { node_id: nodeId, ...storyTimeRequest(storyTimeMs) },
  });
}

export function getAiStatus(): Promise<AiStatus> {
  return invokeDesktop<AiStatus>('ai_status');
}

export function getAiConfig(): Promise<AiConfig> {
  return invokeDesktop<AiConfig>('ai_config');
}

export function updateAiConfig(updates: Partial<AiConfig>): Promise<AiConfig> {
  return invokeDesktop<AiConfig>('ai_config_update', { updates });
}

export function getAiContext(
  nodeId: string,
  storyTimeMs?: number,
): Promise<{ system: string; user: string }> {
  const time = storyTimeRequest(storyTimeMs);
  return invokeDesktop<{ system: string; user: string }>('ai_context_preview', {
    nodeId,
    ...(time.story_time_ms === undefined ? {} : { storyTimeMs: time.story_time_ms }),
  });
}

export function generateChildren(nodeId: string, storyTimeMs?: number): Promise<ChildPlan> {
  return invokeDesktop<ChildPlan>('ai_generate_children', {
    request: { node_id: nodeId, ...storyTimeRequest(storyTimeMs) },
  });
}

// This coordinate is explicit fictional time, not the timeline playhead.
function storyTimeRequest(storyTimeMs?: number): { story_time_ms?: number } {
  if (storyTimeMs === undefined) return {};
  if (!Number.isSafeInteger(storyTimeMs) || storyTimeMs < 0) {
    throw new RangeError('Story time must be a non-negative safe integer in milliseconds');
  }
  return { story_time_ms: storyTimeMs };
}

// --- Writing every missing scene ---

export function previewFill(within: string | null): Promise<FillPreview> {
  return invokeDesktop<FillPreview>('ai_fill_preview', { request: { within } });
}

export function startFill(request: FillRequest): Promise<FillRun> {
  return invokeDesktop<FillRun>('ai_fill_start', { request });
}

export function stopFill(): Promise<FillRun | null> {
  return invokeDesktop<FillRun | null>('ai_fill_stop');
}

export function getFillStatus(): Promise<FillRun | null> {
  return invokeDesktop<FillRun | null>('ai_fill_status');
}

// --- Model Library ---

export function listModels(params?: {
  q?: string;
  model_type?: string;
  limit?: number;
  offset?: number;
}): Promise<ModelListResponse> {
  return invokeDesktop<ModelListResponse>('model_list', {
    params: {
      q: params?.q ?? '',
      model_type: params?.model_type ?? null,
      limit: params?.limit ?? 100,
      offset: params?.offset ?? 0,
    },
  });
}

// --- Export ---

export type ExportFormat = 'pdf' | 'fdx' | 'fountain';

export function exportScript(format: ExportFormat): Promise<{ path: string }> {
  return invokeDesktop<{ path: string }>('script_export', { format });
}

/** Read a screenplay file into a new project, which becomes the open one. */
export function importScript(
  fileName: string,
  text: string,
): Promise<{ project: Project; notices: string[] }> {
  return invokeDesktop('script_import', { request: { file_name: fileName, text } });
}

// --- Screenplay pages ---

export function layoutScript(elements: ScriptElement[]): Promise<ScriptLayout> {
  return invokeDesktop<ScriptLayout>('script_layout', { elements });
}

/** Find the screenplay elements inside each passage of text. */
export function readScriptBlocks(
  blocks: { kind: ScriptBlockKind; text: string; generated: boolean }[],
): Promise<ScriptElement[][]> {
  return invokeDesktop<ScriptElement[][]>('script_read_blocks', { blocks });
}

// --- Persistence ---

export function saveProject(path?: string): Promise<{ saved?: string; error?: string }> {
  return invokeDesktop<{ saved?: string; error?: string }>('project_save', { path });
}

export function loadProject(path: string): Promise<Project> {
  return invokeDesktop<Project>('project_load', { path });
}

export function listProjects(): Promise<{ name: string; path: string; modified: string }[]> {
  return invokeDesktop<{ name: string; path: string; modified: string }[]>('project_list');
}
