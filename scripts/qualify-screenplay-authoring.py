#!/usr/bin/env python3
"""Write, navigate, edit, retime and explicitly update a screenplay in the real app.

Every action is native AT-SPI/X11 input on the page editor and its panels.
Observations of saved data are read-only. Model responses are synthetic.
"""
import faulthandler
import threading

import native_driver as ui


BLUE_LINE = 'Mara carries a blue umbrella.'
EDITED = [(kind, BLUE_LINE if kind == 'action' else text) for kind, text in ui.MANUAL]


class AuthoringProvider(ui.FixtureProvider):
    records = []
    records_lock = threading.Lock()

    def contains_expected_context(self, user, kind):
        if kind == 'recap':
            return ui.GENERATED_TEXT in user
        return ui.contains_scene(user, EDITED if kind == 'preview' else ui.MANUAL)


def leave_and_return(run, scene, saved_before):
    """Leave the page before automatic saving is due; nothing typed may be lost."""
    for workspace in ('Bible graph', 'Both', 'Script'):
        ui.click_toggle(run.application, workspace, run.window)
    texts = [text for _, text in scene]
    ui.wait_for('exact page text after navigation', lambda: ui.page_shows(run.application, texts))
    return ui.wait_saved('exact text saved through navigation', run.database, saved_before, scene)


def author(run):
    application, window, database = run.application, run.window, run.database
    evidence, checkpoint = run.evidence, run.checkpoint
    a_id, b_id = run.fixture['a']['id'], run.fixture['b']['id']

    checkpoint('write the first screenplay on the page and leave it immediately')
    ui.write_scene(application, window, run.fixture['a']['name'], ui.MANUAL)
    a = leave_and_return(run, ui.MANUAL, a_id)
    evidence['manual_creation'] = {'blocks': a, 'exact_text_and_kinds': True,
                                   'navigation_preserved_exact_text': True}

    checkpoint('configure explicit local provider fixture through actual AI panel')
    ui.connect_provider(application, window)
    checkpoint('generate second scene through real desktop provider client')
    ui.select_clip(application, window, run.fixture['b']['name'])
    ui.generate_scene(application, window)
    b = ui.wait_saved('saved generated second scene', database, b_id, [('action', ui.GENERATED_TEXT)])[0]
    if ui.blocks(database, a_id) != a:
        raise RuntimeError('Generation changed the scene the writer wrote')
    evidence['generated_fixture_block'] = {'block_id': b.id, 'revision_event_id': b.revision}

    checkpoint('edit one line on the page and leave it immediately')
    ui.rewrite_line(application, window, ui.MANUAL[1][1], BLUE_LINE)
    edited = leave_and_return(run, EDITED, a_id)
    for before, after in zip(a, edited):
        if after.id != before.id or (after.revision != before.revision) != (after.kind == 'action'):
            raise RuntimeError('Editing one line must revise that saved line and no other')
    if ui.blocks(database, b_id) != [b]:
        raise RuntimeError('A manual edit changed the generated scene')
    evidence['manual_edit'] = {'blocks': edited, 'only_the_edited_line_was_revised': True,
                               'navigation_preserved_exact_text': True}

    checkpoint('retime original scene through native timeline shortcut')
    ui.select_clip(application, window, run.fixture['a']['name'])
    ui.press('alt+Right')
    expected = [block._replace(start_ms=block.start_ms + 1000, end_ms=block.end_ms + 1000)
                for block in edited]
    moved = ui.wait_for('saved screenplay placement after retime', lambda: next(
        (rows for rows in [ui.blocks(database, a_id)] if rows[0].start_ms != edited[0].start_ms), None))
    if moved != expected:
        raise RuntimeError('Retiming changed exact text, a line revision or the wrong range')
    evidence['retime'] = {'before_ms': edited[0][3:5], 'after_ms': moved[0][3:5],
                          'text_and_block_revisions_preserved': True}

    checkpoint('observe affected generated story memory and preview explicit update')
    ui.select_clip(application, window, run.fixture['b']['name'])
    ui.open_proposals(application, window)
    ui.reveal_button(application, 'Preview update', window)
    proposal = ui.wait_for('pending saved proposal', lambda: next(iter(ui.query(database,
        'SELECT id,status,proposed_text FROM propagation_proposals WHERE target_id=?', (b.id,))), None))
    if proposal[1:] != ('pending', ui.PROPOSED_TEXT) or ui.blocks(database, b_id) != [b]:
        raise RuntimeError('Preview did not preserve the saved target text')
    ui.require_accepted_preview(AuthoringProvider.records)
    ui.wait_for('exact proposed text visible', lambda: ui.reveal(application,
        lambda n: n.name == 'Proposed text' and ui.text_of(n) == ui.PROPOSED_TEXT))
    evidence['preview'] = {'proposal_id': proposal[0], 'target_unchanged': True,
                           'exact_updated_manual_context_consumed': True}
    run.capture('eidetic-authoring-preview.png')

    checkpoint('explicitly accept targeted update through GUI')
    ui.reveal_button(application, 'Accept update', window)
    accepted = ui.wait_saved('explicit target commit', database, b_id, [('action', ui.PROPOSED_TEXT)])[0]
    if accepted.id != b.id or accepted.revision == b.revision:
        raise RuntimeError('Accept did not revise the reviewed saved block')
    if ui.blocks(database, a_id) != moved:
        raise RuntimeError('Accept changed the unrelated manual input')
    ui.readable_lines(application, window, ui.PROPOSED_TEXT.split('\n\n'))
    evidence['acceptance'] = {'revision_event_id': accepted.revision, 'input_unchanged': True,
                              'accepted_text_visible_on_the_page': True}
    run.capture('eidetic-authoring-accepted.png')


def main():
    faulthandler.dump_traceback_later(250)
    try:
        with ui.native_run('Authoring', 'authoring', 'authoring_capture_fixture',
                           AuthoringProvider) as run:
            if any(ui.blocks(run.database, run.fixture[scene]['id']) for scene in ('a', 'b')):
                raise RuntimeError('Qualification requires GUI to create the first screenplay')
            run.open_project()
            author(run)
            run.evidence['status'] = 'integrated_authoring_passed_with_http_fixture'
            run.checkpoint('completed real GUI and canonical qualification')
    finally:
        faulthandler.cancel_dump_traceback_later()


if __name__ == '__main__':
    main()
