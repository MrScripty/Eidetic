import type { ScriptImpactCause } from '$lib/scriptTypes.js';

/** Whether scenes came near this one or left. The excerpt then names them. */
export function nearbyScenesChanged({ dependency_id: id }: ScriptImpactCause): boolean {
  return id.endsWith('.context');
}

/** What changed since a scene was written, as the writer would say it. `scene` names the input's. */
export function whatChanged(cause: ScriptImpactCause, scene?: string): string {
  const { input, reason, dependency_id: id } = cause;
  const removed = reason === 'deleted';
  const happened = removed ? 'was removed' : 'changed';
  if (id.endsWith('.bible_context')) return 'Other bible entries now belong with this scene.';
  if (nearbyScenesChanged(cause)) return 'The scenes around this one changed.';
  switch (input.kind) {
    case 'timeline_node':
      if (id.endsWith('.arc_membership')) return 'The arcs this scene belongs to changed.';
      if (id.endsWith(`.timeline_title.${input.node_id}`)) {
        return removed ? 'A clip it was written from was removed.' : 'The name of a clip changed.';
      }
      if (id.endsWith(`.ancestor_notes.${input.node_id}`)) {
        return `The note of the part this scene is in ${happened}.`;
      }
      return `The note of this scene ${happened}.`;
    case 'story_arc_field':
      if (id.endsWith(`.arc_description_applicability.${input.arc_id}`)) {
        return 'An arc of this scene now has a description.';
      }
      return `The ${input.field === 'arc_type' ? 'type' : input.field} of an arc ${happened}.`;
    case 'bible_field':
      return `The ${input.field_key.replaceAll('_', ' ')} of a bible entry ${happened}.`;
    case 'bible_node':
      return removed ? 'A bible entry was removed.' : 'The name of a bible entry changed.';
    case 'bible_edge':
      return `A connection in the bible ${happened}.`;
    case 'script_block':
    case 'script_segment':
      return scene
        ? `You changed ${scene} after this was written.`
        : `A scene next to this one ${happened}.`;
  }
}

/** The exact input, for the detailed review. */
export function scriptImpactCauseLabel(cause: ScriptImpactCause): string {
  if (cause.input.kind === 'timeline_node' && cause.dependency_id.endsWith('.arc_membership'))
    return 'Story arc assignment changed.';
  if (
    cause.input.kind === 'timeline_node' &&
    cause.dependency_id.endsWith(`.timeline_title.${cause.input.node_id}`)
  ) {
    return `Consumed timeline title ${cause.reason === 'deleted' ? 'source was removed.' : 'changed.'}`;
  }
  if (
    cause.input.kind === 'timeline_node' &&
    cause.dependency_id.endsWith(`.ancestor_notes.${cause.input.node_id}`)
  ) {
    return `Ancestor timeline Notes ${cause.reason === 'deleted' ? 'were removed.' : 'changed.'}`;
  }
  if (cause.input.kind === 'timeline_node' && cause.dependency_id.endsWith('.timeline_notes')) {
    return `Timeline Notes ${cause.reason === 'deleted' ? 'were removed.' : 'changed.'}`;
  }
  if (
    cause.input.kind === 'story_arc_field' &&
    cause.dependency_id.endsWith(`.arc_description_applicability.${cause.input.arc_id}`)
  ) {
    return 'Story arc description became available.';
  }
  if (cause.reason === 'context_changed') {
    return cause.dependency_id.endsWith('.bible_context')
      ? 'Bible context membership changed.'
      : 'Screenplay context changed.';
  }
  if (cause.input.kind === 'story_arc_field') {
    return `Story arc ${cause.input.field.replaceAll('_', ' ')} ${cause.reason === 'deleted' ? 'was removed.' : 'changed.'}`;
  }
  const source =
    cause.input.kind === 'script_block'
      ? 'Source screenplay text'
      : cause.input.kind === 'script_segment'
        ? 'Source screenplay segment'
        : cause.input.kind === 'bible_field'
          ? `Bible fact ${cause.input.part_key}.${cause.input.field_key}`
          : cause.input.kind === 'bible_node'
            ? 'Bible name'
            : cause.input.kind === 'bible_edge'
              ? 'Bible relationship'
              : 'Source input';
  return `${source} ${cause.reason === 'deleted' ? 'was removed.' : 'changed.'}`;
}
