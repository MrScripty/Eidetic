import type { ChangeEventId, CommandOutcome, ProjectionEnvelope } from './projectionTypes.js';
import type { NodeId } from './timelineTypes.js';

export type ScriptDocumentId = string;
export type ScriptSegmentId = string;
export type ScriptBlockId = string;
export type ScriptSpanId = string;
export type ScriptLockId = string;
export type ScriptPatchId = string;

export interface ScriptContextBlock {
  document_id: ScriptDocumentId;
  segment_id: ScriptSegmentId;
  block_id: ScriptBlockId;
  source_node_id: string | null;
  revision_event_id: string;
  segment_revision_event_id: string;
  start_ms: number;
  end_ms: number;
  text: string;
  block_kind?: ScriptBlockKind | null;
}

export interface ScriptDocument {
  id: ScriptDocumentId;
  title: string;
  sort_order: number;
}

export interface ScriptSegment {
  id: ScriptSegmentId;
  document_id: ScriptDocumentId;
  source_node_id?: string | null;
  start_ms: number;
  end_ms: number;
  status: ScriptSegmentStatus;
  sort_order: number;
}

export type ScriptSegmentStatus = 'current' | 'stale' | 'regenerating';

export interface ScriptBlock {
  id: ScriptBlockId;
  segment_id: ScriptSegmentId;
  block_kind: ScriptBlockKind;
  text: string;
  sort_order: number;
}

export type ScriptBlockKind =
  | 'scene_heading'
  | 'action'
  | 'character'
  | 'parenthetical'
  | 'dialogue'
  | 'transition'
  | 'shot'
  | 'note';

export interface ScriptSpan {
  id: ScriptSpanId;
  block_id: ScriptBlockId;
  start_byte: number;
  end_byte: number;
  provenance: ScriptSpanProvenance;
}

export type ScriptSpanProvenance = 'ai_generated' | 'user_edited' | 'imported' | 'system';

export interface ScriptLock {
  id: ScriptLockId;
  span_id: ScriptSpanId;
  reason: string;
}

export interface ScriptPatch {
  id: ScriptPatchId;
  document_id: ScriptDocumentId;
  segments: ScriptSegmentProjection[];
}

export interface ScriptSegmentProjection {
  segment: ScriptSegment;
  impact?: ScriptImpactProjection | null;
  blocks: ScriptBlockProjection[];
}

export interface ScriptImpactProjection {
  generation_event_id: string;
  output_block_id?: string | null;
  lineage_available: boolean;
  needs_review: boolean;
  causes: ScriptImpactCause[];
  /** What the story held when the scene was written, and what it holds now. */
  story?: StoryImpactCause[];
  /** Sent back when the writer says the scene still fits. */
  review_keys?: string[];
  fact_edit?: import('./scriptFactTypes.js').ScriptFactEditEvidence | null;
}

export interface StoryImpactCause {
  was: string | null;
  now: string | null;
}

export interface ScriptImpactCause {
  dependency_id: string;
  input:
    | { kind: 'timeline_node'; node_id: string }
    | { kind: 'bible_node'; node_id: string }
    | { kind: 'bible_edge'; edge_id: string }
    | { kind: 'story_arc_field'; arc_id: string; field: 'name' | 'description' | 'arc_type' }
    | {
        kind: 'bible_field';
        node_id: string;
        part_key: string;
        field_key: string;
        field_id?: string | null;
      }
    | { kind: 'script_block'; block_id: string }
    | { kind: 'script_segment'; segment_id: string };
  consumed_revision_event_id: string;
  current_revision_event_id: string | null;
  reason: 'changed' | 'deleted' | 'context_changed';
  input_excerpt: string | null;
}

export interface ScriptBlockProjection {
  block: ScriptBlock;
  revision_event_id?: string | null;
  spans: ScriptSpan[];
  locks: ScriptLock[];
}

export interface ScriptDocumentProjection {
  document: ScriptDocument;
  segments: ScriptSegmentProjection[];
}

export interface SetScriptLockCommand {
  lock_id: ScriptLockId;
  span_id: ScriptSpanId;
  reason: string;
}

export interface ScriptDocumentCommandResponse {
  outcome: CommandOutcome;
  projection: ProjectionEnvelope<ScriptDocumentProjection>;
}

/** A saved block exactly as the editor last read it. */
export interface SceneBlockRef {
  block_id: ScriptBlockId;
  revision_event_id: ChangeEventId;
}

/** An element as it should be saved. The backend assigns a missing id. */
export interface SceneBlockDraft {
  block_id?: ScriptBlockId;
  block_kind: ScriptBlockKind;
  text: string;
}

export interface ReviseSceneCommand {
  document_id: ScriptDocumentId;
  source_node_id: NodeId;
  expected_blocks: SceneBlockRef[];
  blocks: SceneBlockDraft[];
}

export interface StartSceneCommand extends ReviseSceneCommand {
  new_node_id: NodeId;
  new_node_name: string;
  new_blocks: SceneBlockDraft[];
}

export interface ScriptElement {
  kind: ScriptBlockKind;
  text: string;
}

export interface ScriptPageBreak {
  page: number;
  element: number;
  offset: number;
  speaker?: string;
}

export interface ScriptLayout {
  page_count: number;
  breaks: ScriptPageBreak[];
  continued: number[];
  scenes: { element: number; page: number; eighths: number }[];
}
