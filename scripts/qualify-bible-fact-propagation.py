#!/usr/bin/env python3
"""Real Tauri Bible edit -> consumed fact review -> explicit screenplay accept.

Uses the shared AT-SPI/X11 driver and production HTTP fixture boundary.
No injected JS/IPC, database writes, sandbox overrides or real-model claims.
"""
import sqlite3
import threading

import native_driver as ui


RED = "Mara's umbrella is red."
BLUE = "Mara's umbrella is blue."
DRAFT = 'Retained manual draft. The train waits.'
AFTER_ACCEPTANCE = None  # Optional native-only qualification continuation.


class BibleFactProvider(ui.FixtureProvider):
    """Synthetic responses; require exact canonical fact and manual screenplay."""
    records = []
    records_lock = threading.Lock()

    def contains_expected_context(self, user, kind):
        if kind == 'recap':
            return ui.GENERATED_TEXT in user
        fact = BLUE if kind == 'preview' else RED
        return (f'profile.tagline: {fact}' in user and ui.contains_scene(user, ui.MANUAL)
                and (kind != 'preview' or ui.GENERATED_TEXT in user))


def save_fact_control(application, field):
    """Identify the field's immediately following Save by native control geometry."""
    x, y, width, height = field.queryComponent().getExtents(ui.pyatspi.XY_SCREEN)
    candidates = []
    for node in ui.walk(application):
        if node.getRole() != ui.pyatspi.ROLE_PUSH_BUTTON or node.name != 'Save' or not ui.visible(node):
            continue
        sx, sy, sw, sh = node.queryComponent().getExtents(ui.pyatspi.XY_SCREEN)
        if x <= sx < x + width and y + height <= sy <= y + height + 70:
            candidates.append((sy, node))
    if not candidates:
        return None
    candidates.sort(key=lambda item: item[0])
    if len(candidates) > 1 and candidates[0][0] == candidates[1][0]:
        raise RuntimeError('Ambiguous Bible field Save geometry')
    return candidates[0][1]


def fact(database):
    with sqlite3.connect(database.as_uri() + '?mode=ro', uri=True, timeout=2) as connection:
        return connection.execute("SELECT text_value,updated_event_id FROM bible_graph_fields WHERE id='qualification.mara.tagline'").fetchone()


def edit_fact(application, window, database, field, value):
    before = fact(database)
    ui.type_text(field, window, value)
    ui.click_control(ui.wait_for('associated Bible Save', lambda: save_fact_control(application, field)), window)
    return ui.wait_for('exact saved Bible field', lambda: next((row for row in [fact(database)]
        if row[0] == value and row[1] != before[1]), None))


def add_draft(application, window, database, node_id):
    """Add a writer line to the manual scene. The page saves it by itself."""
    ui.add_line(application, window, ui.MANUAL[-1][1], DRAFT)
    return ui.wait_for('saved manual draft', lambda: next((rows for rows in [ui.blocks(database, node_id)]
        if [row.text for row in rows] == [text for _, text in ui.MANUAL] + [DRAFT]), None))


def require_draft_on_page(application):
    ui.wait_for('exact manual draft still on the page', lambda: ui.page_shows(application,
        [text for _, text in ui.MANUAL] + [DRAFT]))


def undo_draft(application, window, database, node_id, original):
    """Take the draft back with Undo; the lines that were there never change."""
    ui.focus_line(application, window, 'manual draft', lambda: ui.line_with(application, DRAFT))
    texts = [text for _, text in ui.MANUAL]
    ui.undo_to(application, window, texts, absent=DRAFT)
    if ui.wait_saved('undone draft', database, node_id, ui.MANUAL) != original:
        raise RuntimeError('Undoing the draft changed the saved manual screenplay')


def propagate(run):
    application, window, database = run.application, run.window, run.database
    evidence, checkpoint, capture = run.evidence, run.checkpoint, run.capture
    a_id, b_id = run.fixture['a']['id'], run.fixture['b']['id']
    original_fact = fact(database)
    if original_fact[0] != RED or ui.blocks(database, a_id) or ui.blocks(database, b_id):
        raise RuntimeError('Unexpected setup canon')

    checkpoint('author exact manual screenplay on the page')
    run.open_project()
    ui.write_scene(application, window, run.fixture['a']['name'], ui.MANUAL)
    a = ui.wait_saved('manual canon', database, a_id, ui.MANUAL)

    checkpoint('generate linked scene consuming exact red Bible field')
    ui.connect_provider(application, window)
    ui.select_clip(application, window, run.fixture['b']['name'])
    ui.generate_scene(application, window)
    b = ui.wait_saved('generated canon', database, b_id, [('action', ui.GENERATED_TEXT)])[0]
    dependencies = ui.query(database, "SELECT d.id,r.target_revision_event_id FROM semantic_dependencies d JOIN semantic_dependency_revisions r ON r.dependency_id=d.id WHERE d.target_field_id='qualification.mara.tagline'")
    if len(dependencies) != 1 or dependencies[0][1] != original_fact[1]:
        raise RuntimeError('Generation did not persist consumed Bible revision')
    evidence['consumed_fact'] = {'dependency_id': dependencies[0][0],
        'revision_event_id': original_fact[1], 'exact_value': RED}

    checkpoint('write a new line, then edit the exact Bible fact and save it')
    drafted = add_draft(application, window, database, a_id)
    field = ui.bible_field(application, window, 'Mara', RED)
    edited = edit_fact(application, window, database, field, BLUE)
    if ui.blocks(database, a_id) != drafted or ui.blocks(database, b_id) != [b]:
        raise RuntimeError('Fact save replaced screenplay')
    require_draft_on_page(application)
    evidence['fact_edit'] = {'before': RED, 'after': BLUE, 'revision_event_id': edited[1],
        'saved_screenplay_preserved': True, 'manual_draft_preserved': True}
    checkpoint('exact fact saved; canonical screenplay and manual draft preserved')
    undo_draft(application, window, database, a_id, a)

    ui.select_clip(application, window, run.fixture['b']['name'])
    ui.review_cause(application, window, 'Bible fact profile.tagline changed.')
    checkpoint('downstream review with Bible timeline and screenplay visible')
    capture('eidetic-bible-fact-review.png')
    ui.open_proposals(application, window)
    ui.reveal_button(application, 'Preview update', window)
    proposal = ui.wait_for('pending proposal', lambda: next(iter(ui.query(database, "SELECT id,status,proposed_text FROM propagation_proposals WHERE target_id=?", (b.id,))), None))
    if proposal[1:] != ('pending', ui.PROPOSED_TEXT) or ui.blocks(database, b_id) != [b]:
        raise RuntimeError('Preview changed saved target')
    ui.require_accepted_preview(BibleFactProvider.records)
    ui.wait_for('exact proposed text visible in pending UI', lambda: ui.reveal(application,
                lambda n: n.name == 'Proposed text' and ui.text_of(n) == ui.PROPOSED_TEXT))
    evidence['preview'] = {'proposal_id': proposal[0], 'target_unchanged': True, 'current_bible_fact_and_exact_manual_context_consumed': True}
    checkpoint('pending targeted preview; explicit acceptance still required')
    capture('eidetic-bible-fact-preview.png')
    ui.reveal_button(application, 'Accept update', window)
    accepted = ui.wait_saved('accepted target', database, b_id, [('action', ui.PROPOSED_TEXT)])[0]
    if accepted.id != b.id or accepted.revision == b.revision:
        raise RuntimeError('Accept did not revise the reviewed saved block')
    if ui.blocks(database, a_id) != a or fact(database) != edited:
        raise RuntimeError('Accept changed source screenplay or Bible')
    bindings = ui.query(database, "SELECT r.target_revision_event_id FROM semantic_dependencies d JOIN semantic_dependency_revisions r ON r.dependency_id=d.id WHERE d.target_field_id='qualification.mara.tagline' AND r.source_revision_event_id=?", (accepted.revision,))
    if bindings != [(edited[1],)]:
        raise RuntimeError('Acceptance did not refresh actual Bible consumption')
    ui.wait_for('accepted screenplay projection clears old review', lambda: ui.review_cleared(application))
    ui.readable_lines(application, window, ui.PROPOSED_TEXT.split('\n\n'))
    evidence['acceptance'] = {'revision_event_id': accepted.revision, 'manual_input_and_fact_unchanged': True, 'refreshed_consumed_fact_revision': edited[1], 'old_review_cleared_in_ui': True, 'canonical_target_visible_in_ui': True}
    checkpoint('explicit acceptance commits only targeted screenplay')
    capture('eidetic-bible-fact-accepted.png')


def main():
    with ui.native_run('Bible fact', 'bible-fact', 'bible_fact_capture_fixture', BibleFactProvider) as run:
        propagate(run)
        if AFTER_ACCEPTANCE is not None:
            AFTER_ACCEPTANCE(run.application, run.window, run.database, run.fixture,
                             run.evidence, run.checkpoint, run.capture)
        run.evidence['status'] = 'native_bible_fact_propagation_passed_with_synthetic_http_fixture'


if __name__ == '__main__':
    main()
