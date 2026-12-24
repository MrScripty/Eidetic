#!/usr/bin/env python3
"""Extend maintained real native Bible qualification with screenplay-aware plans.

All input is native AT-SPI/X11. SQLite observations are read-only. Responses are
explicitly synthetic HTTP fixtures, not evidence of real-model quality.
"""
import importlib.util
import io
import json
from pathlib import Path

spec = importlib.util.spec_from_file_location('bible_capture', Path(__file__).with_name('qualify-bible-fact-propagation.py'))
bible = importlib.util.module_from_spec(spec)
spec.loader.exec_module(bible)
ui = bible.ui


def retold(action, dialogue):
    """The shared manual scene with its action and dialogue lines rewritten."""
    changed = {'action': action, 'dialogue': dialogue}
    return [(kind, changed.get(kind, text)) for kind, text in ui.MANUAL]


MIDNIGHT = retold('Mara takes her blue umbrella.', 'The train leaves at midnight.')
MORNING = retold('Mara takes her blue umbrella.', 'The train leaves in the morning.')
REVIEW = 'Review proposed timeline children'
STALE = 'Child plan story context changed; generate and review a fresh plan before accepting'


class ChildProvider(bible.BibleFactProvider):
    records = []

    def do_POST(self):
        size = int(self.headers.get('Content-Length', '0'))
        if self.path != '/v1/chat/completions' or not 0 < size <= 512_000:
            self.send_error(400)
            return
        data = self.rfile.read(size)
        body = json.loads(data)
        if self.finish_planning(body):
            return
        if body.get('stream') is True:
            original = self.rfile
            self.rfile = io.BytesIO(data)
            try:
                super().do_POST()
            finally:
                self.rfile = original
            return
        user = next((m['content'] for m in body.get('messages', []) if m.get('role') == 'user'), '')
        fresh = ui.contains_scene(user, MORNING)
        kind = 'child_fresh' if fresh else 'child_initial'
        valid = ((fresh or ui.contains_scene(user, MIDNIGHT)) and ui.PROPOSED_TEXT in user
                 and f'profile.tagline: {bible.BLUE}' in user and body.get('stream') is False)
        with self.records_lock:
            accepted = valid and not any(r['kind'] == kind and r.get('accepted') for r in self.records)
            self.records.append({'kind': kind, 'accepted': accepted,
                                 'contains_exact_expected_context': valid,
                                 'stream': False, 'real_model': False})
        if not accepted:
            self.send_error(422, 'Child plan omitted exact canonical screenplay/Bible context')
            return
        name = 'Morning departure' if fresh else 'Midnight departure'
        children = [{'name': f' {name} ', 'outline': f'Mara takes her blue umbrella to the {"morning" if fresh else "midnight"} train.\n',
                     'weight': 1.0, 'location': '', 'characters': [' Mara ', ' '],
                     'props': ['', ' Umbrella ', ' ']}]
        response = json.dumps({'choices': [{'message': {'content': json.dumps(children)}}]}).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(response)))
        self.end_headers()
        self.wfile.write(response)



def saved_plans(database, parent):
    """Plans in the order they were saved. The app creates their table with the first one."""
    if not ui.query(database, "SELECT 1 FROM sqlite_master WHERE type='table' AND name='child_plans'"):
        return []
    return ui.query(database, 'SELECT id,status FROM child_plans WHERE parent_node_id=? ORDER BY rowid', (parent,))


def plan_beats(application, window):
    """Ask for a new plan of the selected scene's beats."""
    ui.click_control(ui.wait_for('reachable scene child planning', lambda: ui.reveal(application,
        lambda n: n.getRole() == ui.pyatspi.ROLE_PUSH_BUTTON
        and n.name in ('Plan beats with AI', 'Plan beats again')
        and n.getState().contains(ui.pyatspi.STATE_ENABLED))), window)


def review_proposal(application, name):
    # WebKit exposes inline strong text within the list item's text range,
    # not as an independently queryable exact-name object. Scope the read
    # to the named review section.
    section = ui.reveal(application, lambda n: n.name == REVIEW)
    return section if section and any(name in ui.text_of(n) for n in ui.walk(section)) else None


def review_closed(application):
    application.clear_cache()
    return not any(n.name == REVIEW for n in ui.walk(application))


def list_saved_plans(application, window, name):
    ui.reveal_button(application, 'Saved plans', window)
    return ui.wait_for('saved timeline plans in real UI', lambda: ui.reveal(application,
        lambda n: n.name == 'Saved timeline plans'
        and any(name in ui.text_of(child) for child in ui.walk(n))))


def reopen_only_plan(application, window, name):
    """Open the scene's one pending plan from its saved list, never by generating again."""
    section = list_saved_plans(application, window, name)
    ui.reveal_button(section, 'Review plan 1', window)
    return ui.wait_for('saved child proposal reopened', lambda: review_proposal(application, name))


def child_flow(application, window, database, fixture, evidence, checkpoint, capture):
    a, b = fixture['a']['id'], fixture['b']['id']
    original_b = ui.blocks(database, b)

    def manual_save(before, after):
        """Rewrite the changed lines on the page; no other saved line may be revised."""
        saved = ui.wait_saved('expected manual source', database, a, before)
        for (_, old), (_, new) in zip(before, after):
            if old != new:
                ui.rewrite_line(application, window, old, new)
        rows = ui.wait_saved('exact new saved source screenplay', database, a, after)
        for old, new in zip(saved, rows):
            if new.id != old.id or (new.revision != old.revision) != (new.text != old.text):
                raise RuntimeError('Manual edit must revise the rewritten lines and no other')
        return rows

    def children():
        return ui.query(database, 'SELECT id,name,content_json FROM nodes WHERE parent_id=? ORDER BY id', (b,))

    def plans():
        return saved_plans(database, b)

    def canonical_proposal(plan_id, name, departure):
        rows = ui.query(database, 'SELECT name,outline,location FROM child_plan_children WHERE plan_id=? ORDER BY child_index', (plan_id,))
        expected = [(name, f'Mara takes her blue umbrella to the {departure} train.', None)]
        references = ui.query(database, 'SELECT reference_kind,reference_text,sort_order FROM child_plan_child_references WHERE plan_id=? ORDER BY reference_kind,sort_order', (plan_id,))
        if rows != expected or references != [('character', 'Mara', 0), ('prop', 'Umbrella', 0)]:
            raise RuntimeError('Durable reviewed proposal differs from canonicalized synthetic provider material')
        return {'children': rows, 'references': references,
                'raw_fixture_has_padded_name_trailing_outline_newline_empty_location_and_padded_blank_references': True}

    checkpoint('manual screenplay save changes exact evidence for downstream timeline planning')
    first = manual_save(ui.MANUAL, MIDNIGHT)
    ui.select_clip(application, window, fixture['b']['name'])
    old_children = children()
    plan_beats(application, window)
    initial = ui.wait_for('pending screenplay-aware child plan', lambda: next((row for row in plans() if row[1] == 'pending'), None))
    ui.wait_for('proposed timeline material visible', lambda: review_proposal(application, 'Midnight departure'))
    if children() != old_children or ui.blocks(database, a) != first or ui.blocks(database, b) != original_b:
        raise RuntimeError('Child planning changed canonical timeline or screenplay before acceptance')
    evidence['child_planning'] = {'initial_plan_id': initial[0], 'pending_preserves_children_and_screenplay': True,
                                  'first_manual_edit': MIDNIGHT, 'real_model': False,
                                  'initial_canonical_proposal': canonical_proposal(initial[0], 'Midnight departure', 'midnight')}
    checkpoint('reviewable child proposal; no automatic apply')
    capture('eidetic-child-plan-pending.png')

    latest = manual_save(MIDNIGHT, MORNING)
    # The selected scene follows the caret, so go back and reopen the same saved plan.
    ui.select_clip(application, window, fixture['b']['name'])
    reopen_only_plan(application, window, 'Midnight departure')
    ui.reveal_button(application, 'Accept timeline plan', window)
    ui.wait_for('visible stale child plan refusal', lambda: ui.reveal(application,
        lambda n: ui.text_of(n).strip() == STALE))
    if plans()[0] != initial or children() != old_children or ui.blocks(database, a) != latest or ui.blocks(database, b) != original_b:
        raise RuntimeError('Stale child acceptance changed canonical material or plan status')
    evidence['child_planning']['stale_acceptance_refused_and_pending_retained'] = True
    checkpoint('intervening manual screenplay edit refuses the old child plan')
    capture('eidetic-child-plan-refused.png')

    plan_beats(application, window)
    fresh = ui.wait_for('fresh pending child plan', lambda: next((row for row in plans() if row[0] != initial[0] and row[1] == 'pending'), None))
    ui.wait_for('fresh proposed timeline material visible', lambda: review_proposal(application, 'Morning departure'))
    evidence['child_planning']['fresh_canonical_proposal'] = canonical_proposal(fresh[0], 'Morning departure', 'morning')
    ui.reveal_button(application, 'Accept timeline plan', window)
    ui.wait_for('explicitly accepted new child plan', lambda: next((row for row in plans() if row == (fresh[0], 'applied')), None))
    accepted_children = ui.wait_for('canonical proposed child material', lambda: children() if any(row[1] == 'Morning departure' for row in children()) else None)
    if ui.blocks(database, a) != latest or ui.blocks(database, b) != original_b or bible.fact(database)[0] != bible.BLUE:
        raise RuntimeError('Child acceptance rewrote saved screenplay or Bible')
    evidence['child_planning'].update(status='native_child_plan_memory_passed_with_synthetic_http_fixture', fresh_plan_id=fresh[0], final_manual_edit=MORNING,
                                     accepted_children=accepted_children,
                                     explicit_timeline_acceptance_preserved_screenplay_and_bible=True)
    ui.wait_for('accepted child review cleared in the real UI', lambda: review_closed(application))
    ui.wait_for('child acceptance acknowledged and selected projection refreshed', lambda: ui.reveal(application,
        lambda n: n.getRole() == ui.pyatspi.ROLE_PUSH_BUTTON and n.name == 'Plan beats again'
        and n.getState().contains(ui.pyatspi.STATE_ENABLED)))
    rendered = ui.wait_for('accepted child in the native timeline',
        lambda: ui.timeline_clip(application, 'Morning departure'))
    evidence['child_planning'].update(review_cleared_in_ui=True,
        accepted_child_visible_in_native_timeline=True,
        accepted_child_native_bounds=ui.bounds(rendered))
    checkpoint('fresh screenplay-aware timeline plan accepted explicitly')
    capture('eidetic-child-plan-accepted.png')
    readable = ui.readable_lines(application, window, [text for _, text in MORNING])
    if ui.blocks(database, a) != latest or ui.blocks(database, b) != original_b:
        raise RuntimeError('Scrolling the page changed saved screenplay')
    visible_beat = ui.wait_for('accepted beat remains visible beside the page',
        lambda: ui.timeline_clip(application, 'Morning departure'))
    evidence['readable_writing_area'] = {'expected_saved_text': MORNING, **readable,
        'accepted_child_native_bounds': ui.bounds(visible_beat),
        'model_responses': 'synthetic localhost HTTP/SSE'}
    checkpoint('readable saved screenplay, Bible and accepted timeline together')
    capture('eidetic-story-memory-readable.png')


if __name__ == '__main__':
    bible.BibleFactProvider = ChildProvider
    bible.AFTER_ACCEPTANCE = child_flow
    bible.main()
