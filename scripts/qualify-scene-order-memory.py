#!/usr/bin/env python3
"""Prototype native views of a public-service scene reorder and GUI review.

Setup uses real public services and a synthetic production HTTP/SSE provider.
GUI manual edit/preview/accept use AT-SPI geometry, scrolling and X11 input.
No pixel changes, injected JS/IPC, database writes, or model-quality claims.
"""
import threading

import native_driver as ui


GENERATED = 'Synthetic generation: B waits at the station.'
MANUAL = 'Manual B: retain this station beat.'
PROPOSED = 'Synthetic preview: B follows the newly preceding E.'
FACT = "Mara's umbrella is blue."


class SceneOrderProvider(ui.FixtureProvider):
    records = []
    records_lock = threading.Lock()

    def contains_expected_context(self, user, kind):
        expected = ('F', 'E', 'C', 'D') if kind == 'preview' else ('A', 'F', 'C', 'D')
        excluded = 'A' if kind == 'preview' else 'E'
        return (all(f'Exact authored scene {letter}.\n\n' in user for letter in expected)
                and f'Exact authored scene {excluded}.\n\n' not in user
                and ('profile.tagline: ' if kind == 'preview' else 'Mara, tagline: ') + FACT in user
                and (kind != 'preview' or (ui.contains_scene(user, [('action', MANUAL)])
                                           and 'context_changed' in user)))

    def response_text(self, kind):
        # Models often end with blank lines. They must not reach the screenplay.
        return (PROPOSED if kind == 'preview' else GENERATED) + '\n\n'


def scene_order(database):
    return [row[0] for row in ui.query(database, "SELECT name FROM nodes WHERE level='Scene' ORDER BY start_ms,sort_order,id")]


def review_reorder(run):
    application, window, database = run.application, run.window, run.database
    evidence, checkpoint, capture, fixture = run.evidence, run.checkpoint, run.capture, run.fixture
    b_id = fixture['b']['id']
    evidence['reorder'] = {key: fixture[key] for key in ('before_order', 'after_order', 'reorder_route')}
    expected_order = ['SCENE ' + letter for letter in fixture['after_order']]
    # Public fixture asserts membership and unchanged target; this read independently confirms order.
    actual_order = scene_order(database)
    if actual_order != expected_order:
        raise RuntimeError('Actual saved scene order differs: ' + repr(actual_order))
    original = {s['id']: ui.blocks(database, s['id']) for s in fixture['scenes']}
    if [row.text for row in original[b_id]] != [GENERATED]:
        raise RuntimeError('Unexpected initial B')
    ui.require_planned_scene()

    checkpoint('replace generated B with exact human text on the page')
    run.open_project()
    ui.rewrite_line(application, window, GENERATED, MANUAL)
    b = ui.wait_saved('saved exact human B', database, b_id, [('action', MANUAL)])[0]
    if b.id != original[b_id][0].id or b.revision == original[b_id][0].revision:
        raise RuntimeError('Editing generated text must revise the same saved block')
    evidence['manual_edit'] = {'exact_text': MANUAL, 'revision_event_id': b.revision}
    ui.connect_provider(application, window)
    ui.bible_field(application, window, 'Mara', FACT)
    ui.select_clip(application, window, 'SCENE B')
    ui.review_cause(application, window, 'The scenes around this one changed.')
    # The same notice names the exact entering/displaced scenes.
    ui.review_cause(application, window, 'Now nearby: SCENE E. No longer nearby: SCENE A.')
    checkpoint('native downstream review; human B and actual order preserved')
    capture('eidetic-scene-order-review.png')

    ui.open_proposals(application, window)
    ui.reveal_button(application, 'Preview update', window)
    proposal = ui.wait_for('pending proposal', lambda: next(iter(ui.query(database, "SELECT id,status,proposed_text FROM propagation_proposals WHERE target_id=?", (b.id,))), None))
    if proposal[1:] != ('pending', PROPOSED) or ui.blocks(database, b_id) != [b]:
        raise RuntimeError('Preview changed saved human B')
    ui.require_accepted_preview(SceneOrderProvider.records)
    ui.wait_for('exact proposed text', lambda: ui.reveal(application, lambda n: n.name == 'Proposed text' and ui.text_of(n) == PROPOSED))
    evidence['preview'] = {'proposal_id': proposal[0], 'target_unchanged': True, 'entered_E_consumed_and_displaced_A_excluded': True}
    checkpoint('pending fresh-window preview; explicit acceptance required')
    capture('eidetic-scene-order-preview.png')

    ui.reveal_button(application, 'Accept update', window)
    accepted = ui.wait_saved('accepted B', database, b_id, [('action', PROPOSED)])[0]
    if accepted.id != b.id or accepted.revision == b.revision:
        raise RuntimeError('Accept did not revise the reviewed saved block')
    for node_id, rows in original.items():
        if node_id != b_id and ui.blocks(database, node_id) != rows:
            raise RuntimeError('Acceptance changed unrelated human screenplay')
    if scene_order(database) != expected_order:
        raise RuntimeError('Acceptance changed the saved scene order')
    ui.wait_for('old review cleared after UI refresh', lambda: ui.review_cleared(application))
    ui.readable_lines(application, window, [PROPOSED])
    evidence['acceptance'] = {'revision_event_id': accepted.revision, 'only_B_changed': True,
                              'old_review_cleared_in_ui': True, 'canonical_target_revealed_by_normal_scroll': True}
    checkpoint('explicit native acceptance commits only B and reveals canonical target')
    capture('eidetic-scene-order-accepted.png')


def main():
    with ui.native_run('Scene order', 'scene-order', 'scene_order_capture_fixture', SceneOrderProvider,
                       capture_label='prototype views',
                       setup_route='public native services; six-scene reorder before GUI launch') as run:
        review_reorder(run)
        run.evidence['status'] = 'native_scene_order_memory_passed_with_synthetic_http_fixture'


if __name__ == '__main__':
    main()
