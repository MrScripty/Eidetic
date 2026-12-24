#!/usr/bin/env python3
"""Real native create/select/author/generate, plus refusal of an outdated answer.

Production HTTP/SSE client with explicitly synthetic responses. No injected IPC,
JS, SQLite writes, reopening after scene creation, pixel edits or model-quality claim.
"""
import hashlib
import json
import threading
import time

import native_driver as ui


NOTES = 'Exact new scene notes: Mara waits beside the station.\n'
SETTLED = 'the last train is cancelled'
CHANGED_NOTES = 'Exact changed scene notes: Mara has already left the station.\n'
ANCHOR = 'Exact manual new-scene anchor B.\n'
A = 'Exact existing authored scene A.\n\n'
OUTPUT = 'Synthetic immediate output: Mara waits beside the station.'
HUMAN = 'Exact human line saved during delayed generation.\n\n'
DELAYED = 'Synthetic delayed response that must not enter the script.'
# The page keeps the breaks at the end of the writer's line.
SHOWN = [OUTPUT, ANCHOR]
BLOCKED = 'zq'
# The manual anchor is the only text of scene B the prompt may show. The AI writes
# the two gaps around it and never returns it.
SCENE = ('[GAP 1]\n[ANCHOR 1 of 1 | between gap 1 and gap 2 | block_type=action]\n'
         f'{ANCHOR}\n[/ANCHOR 1]\n[GAP 2]\n')
REFUSAL = ('The story changed while the AI was writing',
           'Its draft was based on the old version, so it was not used.')


def gap_answer(text):
    """The draft goes before the anchor; nothing is added after it."""
    return f'[GAP 1]\n{text}\n[/GAP 1]\n[GAP 2]\n[/GAP 2]\n'


def shown_script(rows):
    """Saved scenes as the prompt shows them: their text, with a rule between scenes."""
    shown, segment = '', None
    for row in rows:
        if segment not in (None, row[1]):
            shown += '---\n'
        segment = row[1]
        shown += row[-1] if row[-1].endswith('\n') else row[-1] + '\n'
    return shown


def exact_context(user, expected):
    """Exact saved script around the scene, in order, and the scene itself as gaps.

    Scene B appears only as the gapped scene, never as context. A swapped, extra,
    duplicated or obsolete text therefore cannot pass. Headings and instructions
    are not checked. Which saved revisions were shown is on the saved command;
    see consumed_rows.
    """
    return (user.count(f'\n{shown_script(expected)}\n') == 1
            and user.count(SCENE) == 1
            and user.count(NOTES) == 1
            and user.count("Mara, tagline: Mara's umbrella is blue.") == 1
            and all(user.count(text.strip()) == sum(row[-1] == text for row in expected) + (text == ANCHOR)
                    for text in (ANCHOR, A, OUTPUT, HUMAN, DELAYED)))


def consumed_rows(command):
    """Identity, revisions, kind and text of each block the saved scene was written from."""
    return [tuple(block[key] for key in ('document_id', 'segment_id', 'block_id', 'revision_event_id',
                                         'segment_revision_event_id', 'start_ms', 'end_ms', 'block_kind', 'text'))
            for block in command['script_inputs']]


def context_rows(database, target_segment):
    """Saved screenplay outside the target scene, in presentation order."""
    return [row for row in canonical_rows(database) if row[1] != target_segment]


def canonical_rows(database):
    return ui.query(database, '''SELECT s.document_id,s.id,b.id,b.updated_event_id,s.updated_event_id,s.start_ms,s.end_ms,b.block_kind,b.text
        FROM script_segments s JOIN script_blocks b ON b.segment_id=s.id JOIN script_documents d ON d.id=s.document_id
        WHERE s.document_id='script.document.main' AND s.deleted_event_id IS NULL AND b.deleted_event_id IS NULL AND d.deleted_event_id IS NULL
        ORDER BY s.start_ms,s.sort_order,s.id,b.sort_order,b.id''')


def generation_commands(database):
    return ui.query(database, "SELECT id,payload_json FROM commands WHERE payload_type='script.generate_block' ORDER BY rowid")


def saved_facts(database):
    return ui.query(database, 'SELECT source,status,value_text,created_event_id,updated_event_id FROM story_facts ORDER BY number')


def saved_notes(database, node_id):
    return json.loads(ui.query(database, 'SELECT content_json FROM nodes WHERE id=?', (node_id,))[0][0])['notes']


def write_note(application, window, database, node_id, text):
    """The scene note saves when the writer leaves it. Ctrl+I goes back to the page."""
    field = ui.wait_for('scene note', lambda: ui.reveal(application, lambda n:
        n.getState().contains(ui.pyatspi.STATE_EDITABLE) and n.name == 'Note: what happens here'))
    ui.type_text(field, window, text)
    ui.press('ctrl+i')
    ui.wait_for('exact saved scene note', lambda: saved_notes(database, node_id) == text)
    ui.open_scene_details(application, window)


class CanonicalProvider(ui.FixtureProvider):
    records = []
    records_lock = threading.Lock()
    expected = {}
    delayed_seen = threading.Event()
    release = threading.Event()

    def do_POST(self):
        size = int(self.headers.get('Content-Length', '0'))
        if self.path != '/v1/chat/completions' or not 0 < size <= 512000:
            self.send_error(400)
            return
        try:
            body = json.loads(self.rfile.read(size))
            user = next(m['content'] for m in body['messages'] if m['role'] == 'user')
        except (ValueError, KeyError, StopIteration, TypeError):
            self.send_error(400)
            return
        if self.finish_planning(body):
            return
        with self.records_lock:
            generations = sum(r.get('accepted', False) and r['kind'] == 'generation' for r in self.records)
            phase = f'generation{generations + 1}'
            expected = self.expected.get(phase)
            exact = expected is not None and exact_context(user, expected)
            # Only the first scene's plan settles a fact, and its prose must be told once.
            told = user.count(SETTLED) == (1 if phase == 'generation1' and self.settles else 0)
            accepted = (body.get('stream') is True and exact and told and phase in ('generation1', 'generation2')
                        and not any(r.get('accepted') and r['phase'] == phase for r in self.records))
            record = {'kind': 'generation', 'phase': phase,
                      'ordered_script_context_exact': exact, 'settled_fact_told_as_planned': told, 'accepted': accepted, 'stream': body.get('stream') is True,
                      'real_model': False, 'user_sha256': hashlib.sha256(user.encode()).hexdigest()}
            if expected is not None:
                record['expected_block_ids'] = [row[2] for row in expected]
                record['expected_section_sha256'] = hashlib.sha256(shown_script(expected).encode()).hexdigest()
            self.records.append(record)
        if not accepted:
            self.send_error(422, 'Exact canonical HTTP fixture request required')
            return
        if phase == 'generation2':
            self.delayed_seen.set()
            if not self.release.wait(timeout=90):
                self.send_error(504, 'Native edit did not release fixture')
                return
        text = gap_answer(DELAYED if phase == 'generation2' else OUTPUT)
        data = (f'data: {json.dumps({"choices": [{"delta": {"content": text}}]})}\n\ndata: [DONE]\n\n').encode()
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def create_and_write(run):
    """Create, describe and begin a scene in the GUI; return its identity and saved anchor."""
    application, window, database = run.application, run.window, run.database
    initial_ids = {row[0] for row in ui.query(database, 'SELECT id FROM nodes')}
    run.open_project()
    ui.connect_provider(application, window)
    ui.select_clip(application, window, run.fixture['sequence']['name'])
    ui.reveal_button(application, 'Add scene', window)
    b = ui.wait_for('new canonical GUI-created scene', lambda: next((row for row in ui.query(database,
        "SELECT id,parent_id,start_ms,end_ms,name FROM nodes WHERE level='Scene'") if row[0] not in initial_ids), None))
    if b[1:] != (run.fixture['sequence']['id'], 0, 600000, 'New Scene'):
        raise RuntimeError('GUI child did not use canonical selected parent/range')
    b_id = b[0]
    run.evidence['creation'] = {'node_id': b_id, 'parent_id': b[1], 'start_ms': b[2], 'end_ms': b[3],
        'exact_name': b[4], 'route': 'native Add scene in selected Sequence; automatic canonical child selection'}
    ui.wait_for('new scene selected in editor', lambda: ui.find(application,
        lambda n: n.getRole() == ui.pyatspi.ROLE_HEADING and n.name == 'New Scene'))
    write_note(application, window, database, b_id, NOTES)
    ui.write_scene(application, window, 'New Scene', [('action', ANCHOR)])
    anchor = ui.wait_saved('exact canonical manual B anchor', database, b_id, [('action', ANCHOR)])[0]
    ui.bible_field(application, window, 'Mara', "Mara's umbrella is blue.")
    if [row[-1] for row in canonical_rows(database)] != [ANCHOR, A]:
        raise RuntimeError('Unexpected canonical initial context order')
    run.evidence['manual_anchor'] = {'exact_text': ANCHOR, 'revision_event_id': anchor.revision}
    run.checkpoint('native create/select/notes/manual anchor; no project reopen')
    run.capture('eidetic-canonical-scene-created.png')
    return b_id, anchor


def generate_around(run, b_id, anchor, original_a):
    """Generate around the anchor from exactly the saved context; return the whole scene."""
    application, window, database = run.application, run.window, run.database
    CanonicalProvider.expected['generation1'] = context_rows(database, f'script.segment.{b_id}')
    shown = canonical_rows(database)  # The scene's own anchor is shown too, as gaps around it.
    number = ui.query(database, 'SELECT number FROM story_scenes WHERE node_id=?', (b_id,))[0][0]
    CanonicalProvider.settles = (f'S{number}', [{'about': 'Mara', 'kind': 'knows', 'value': SETTLED}])
    if saved_facts(database):
        raise RuntimeError('Unexpected story facts before the first generated scene')
    ui.generate_scene(application, window)
    scene = ui.wait_saved('new scene canonical generated output', database, b_id,
                          [('action', OUTPUT), ('action', ANCHOR)])
    ui.require_planned_scene()
    commands = generation_commands(database)
    command = json.loads(commands[-1][1])
    if consumed_rows(command) != shown:
        raise RuntimeError('Saved command does not record the exact script it was shown')
    # The fact this scene settles is saved by the same change as its text.
    if saved_facts(database) != [('ai', 'current', SETTLED, scene[0].revision, scene[0].revision)]:
        raise RuntimeError('Planned fact was not saved in the same change as the scene')
    binding = command['target_binding']
    if (len(commands) != 1 or binding['node_id'] != b_id or binding['notes'] != NOTES
            or binding['segment_revision_event_id'] != anchor.revision
            or binding['block_revision_event_id'] is not None):
        raise RuntimeError('Generated command lost exact canonical admission custody')
    if ui.blocks(database, run.fixture['a']['id']) != original_a or scene[1] != anchor:
        raise RuntimeError('Initial generation changed human screenplay')
    ui.readable_lines(application, window, SHOWN)
    run.evidence['generation'] = {'revision_event_id': scene[0].revision, 'target_binding': binding,
        'settled_fact_saved_with_scene': SETTLED,
        'manual_anchor_unchanged': True, 'A_unchanged': True, 'project_reopened_after_creation': False}
    run.checkpoint('native generation immediately after canonical scene creation; saved output visible')
    run.capture('eidetic-canonical-scene-generated.png')
    return scene


def refuse_outdated_answer(run, b_id, scene):
    """Change the scene's note while its answer is paused; the late answer must write nothing."""
    application, window, database = run.application, run.window, run.database
    a_id = run.fixture['a']['id']
    CanonicalProvider.expected['generation2'] = context_rows(database, f'script.segment.{b_id}')
    if [row[-1] for row in canonical_rows(database)] != [OUTPUT, ANCHOR, A]:
        raise RuntimeError('Unexpected regeneration context order')
    facts = saved_facts(database)
    CanonicalProvider.settles = None
    ui.generate_scene(application, window)
    ui.wait_for('paused second production HTTP request', CanonicalProvider.delayed_seen.is_set)

    # The page keeps the scene being written closed to typing. The line saved in
    # scene A right after proves that these key presses do reach the page.
    ui.focus_line(application, window, 'generated line of the busy scene', lambda: ui.line_with(application, OUTPUT))
    ui.type_line(BLOCKED)
    ui.rewrite_line(application, window, A, HUMAN)
    human = ui.wait_saved('human line saved in another scene', database, a_id, [('action', HUMAN)])
    if not ui.page_shows(application, SHOWN) or ui.blocks(database, b_id) != scene:
        raise RuntimeError('Typing changed a scene while the AI was writing it')
    ui.select_clip(application, window, 'New Scene')
    write_note(application, window, database, b_id, CHANGED_NOTES)
    commands = generation_commands(database)
    run.evidence['saved_during_delay'] = {'human_line': HUMAN, 'revision_event_id': human[0].revision,
        'changed_note': CHANGED_NOTES, 'busy_scene_refused_typing': True,
        'generation_command_count': len(commands)}
    run.checkpoint('human line and changed scene note saved while second HTTP response is paused')

    CanonicalProvider.release.set()
    def visible_refusal():
        def said(node):
            return [text for text in (ui.text_of(part).strip() for part in ui.walk(node)) if text]
        banner = ui.reveal(application, lambda n: n.getRoleName() in ('alert', 'notification')
                           and all(any(line in text for text in said(n)) for line in REFUSAL))
        if banner is None:
            return None
        run.evidence['refusal_accessibility'] = {'role': banner.getRoleName(), 'exact_text': said(banner)}
        return banner
    ui.wait_for('visible stale generation refusal', visible_refusal)
    # A late write would follow the refusal, so look again after automatic saving is due.
    time.sleep(2)
    if (ui.blocks(database, b_id) != scene or ui.blocks(database, a_id) != human
            or saved_notes(database, b_id) != CHANGED_NOTES or generation_commands(database) != commands
            or saved_facts(database) != facts):
        raise RuntimeError('Delayed response changed human text, the scene note, story facts or history')
    if any(DELAYED in text for _, text in ui.page_lines(application)):
        raise RuntimeError('Refused text is still shown on the page')
    ui.readable_lines(application, window, SHOWN)
    run.evidence['delayed_refusal'] = {'generation_commands_unchanged': True, 'visible_native_refusal': True,
        'human_line_anchor_saved_scene_and_facts_unchanged': True, 'refused_text_absent_from_page': True}
    run.checkpoint('stale output refused; human text, saved scene and changed note retained')
    run.capture('eidetic-canonical-scene-refused.png')


def main():
    try:
        with ui.native_run('Canonical scene', 'canonical-scene', 'canonical_scene_capture_fixture',
                           CanonicalProvider, capture_label='prototype views',
                           setup_route='public services prepare existing A/Sequence/Bible before GUI launch') as run:
            original_a = ui.blocks(run.database, run.fixture['a']['id'])
            b_id, anchor = create_and_write(run)
            scene = generate_around(run, b_id, anchor, original_a)
            refuse_outdated_answer(run, b_id, scene)
            run.evidence['status'] = 'native_canonical_scene_generation_passed_with_synthetic_http_fixture'
    finally:
        CanonicalProvider.release.set()


if __name__ == '__main__':
    main()
