"""Shared driver for the native checks: the real Tauri window, its saved data and its evidence.

Input is AT-SPI geometry and X11 only. Fail closed if the app, the accessibility
tree or a saved change is absent. Never inject JavaScript, replace IPC, write to
the database, disable a sandbox or capture a browser preview.
"""
from collections import namedtuple
from contextlib import contextmanager
from datetime import datetime, timezone
import hashlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import signal
import sqlite3
import struct
import subprocess
import threading
import time

import pyatspi
from gi.repository import Atspi, GLib


DEADLINE = time.monotonic() + 270
NATIVE_WINDOW_PID = None
ACCESSIBILITY_RETIREMENTS = 0
TYPED_TEXT_OBSERVATIONS = []

# The story every Bible and authoring check shares, one entry per screenplay line.
MANUAL = [('scene_heading', 'INT. CAFE - NIGHT'), ('action', 'Mara carries a red umbrella.'),
          ('character', 'ELI'), ('dialogue', 'The last train is still waiting.')]
GENERATED_TEXT = "EXT. STATION - NIGHT\n\nEli spots Mara and her red umbrella."
PROPOSED_TEXT = "EXT. STATION - NIGHT\n\nEli spots Mara and her blue umbrella."

Block = namedtuple('Block', 'id text revision start_ms end_ms kind')


def command(*args):
    return subprocess.check_output(args, text=True, timeout=15).strip()


def wait_for(description, check):
    global ACCESSIBILITY_RETIREMENTS
    while time.monotonic() < DEADLINE:
        if NATIVE_WINDOW_PID is not None and not Path(f'/proc/{NATIVE_WINDOW_PID}').exists():
            raise RuntimeError('Native application exited during qualification')
        try:
            found = check()
        except GLib.Error as error:
            # WebKit retires DOM accessibility objects while switching views.
            # Reacquire from the refreshed root on the next bounded poll only.
            if (error.domain != 'atspi_error' or error.code != 0
                    or 'application no longer exists' not in error.message.lower()):
                raise
            ACCESSIBILITY_RETIREMENTS += 1
            found = None
        except ValueError as error:
            # pyatspi can report a retired WebKit object's child count as -1.
            # Retry only this exact native enumeration failure from a fresh
            # root; keep unrelated ValueErrors and the global deadline visible.
            if str(error) != '__len__() should return >= 0':
                raise
            ACCESSIBILITY_RETIREMENTS += 1
            found = None
        if found:
            return found
        time.sleep(0.25)
    raise RuntimeError(f"Timed out waiting for {description}")


def walk(root):
    # Bound traversal even if a broken accessibility tree cycles or expands.
    pending = [root]
    visited = 0
    while pending:
        node = pending.pop()
        visited += 1
        if visited > 3000:
            raise RuntimeError("Accessibility tree exceeds capture traversal bound")
        yield node
        pending.extend(reversed(list(node)))


def visible(node):
    return node.getState().contains(pyatspi.STATE_SHOWING)


def bounds(node):
    return list(node.queryComponent().getExtents(pyatspi.XY_SCREEN))


def find(root, predicate):
    root.clear_cache()
    for node in walk(root):
        if visible(node) and predicate(node):
            return node
    return None


def button_label_matches(name, label, prefix=False):
    name = " ".join((name or "").split())
    return name == label or prefix and name.startswith(label)


def control_click_point(rect, geometry):
    x, y, width, height = rect
    left, top = geometry["X"], geometry["Y"]
    if (width <= 0 or height <= 0 or x < left or y < top
            or x + width > left + geometry["WIDTH"]
            or y + height > top + geometry["HEIGHT"]):
        raise RuntimeError("Control bounds are outside the verified native window")
    return x + width // 2, y + height // 2


def click_control(node, window, rect=None):
    if rect is None:
        rect = node.queryComponent().getExtents(pyatspi.XY_SCREEN)
    geometry = dict(line.split("=", 1) for line in command(
        "xdotool", "getwindowgeometry", "--shell", window).splitlines())
    point = control_click_point(rect, {key: int(value) for key, value in geometry.items()})
    print(f"Native pointer input: control={(node.name or '')[:100]!r}, bounds={tuple(rect)}, point={point}",
          flush=True)
    command("xdotool", "windowfocus", "--sync", window)
    command("xdotool", "mousemove", str(point[0]), str(point[1]))
    # The hosted --sync move stalled on a repeated target coordinate.
    # Verify exact native pointer coordinates before clicking instead.
    def pointer_positioned():
        location = dict(line.split("=", 1) for line in command(
            "xdotool", "getmouselocation", "--shell").splitlines())
        return (int(location["X"]), int(location["Y"])) == point
    wait_for("native pointer at verified control", pointer_positioned)
    command("xdotool", "click", "1")


def click_button(root, label, window, prefix=False):
    node = wait_for(
        f"visible button {label}",
        lambda: find(root, lambda node: node.getRole() == pyatspi.ROLE_PUSH_BUTTON
                     and node.getState().contains(pyatspi.STATE_ENABLED)
                     and button_label_matches(node.name, label, prefix)),
    )
    click_control(node, window)


def text_of(node):
    try:
        text = node.queryText()
        return text.getText(0, min(text.characterCount, 4096))
    except NotImplementedError:
        return node.name or ""


def file_hash(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def validate_capture_png(path):
    size = path.stat().st_size
    if size > 5 * 1024**2:
        path.unlink()
        raise RuntimeError(f"Native PNG exceeds the 5 MiB upload bound: {size} bytes")
    with path.open("rb") as stream:
        header = stream.read(24)
    if (len(header) != 24
            or header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR"):
        raise RuntimeError(f"Invalid or oversized native PNG: {size} bytes")
    width, height = struct.unpack(">II", header[16:24])
    if not (1024 <= width <= 4096 and 720 <= height <= 4096):
        raise RuntimeError(f"Native PNG dimensions outside main-window bounds: {width}x{height}")
    return width, height


def capture_native_window(window, path, screen_read=False):
    arguments = ["import", "-window", window]
    if screen_read:
        arguments.append("-screen")
    subprocess.run([*arguments, str(path)], check=True, timeout=10)
    validate_capture_png(path)
    return file_hash(path)


def sanitized_log(raw, replacements):
    raw = re.sub(r"\x1b\[[0-9;]*[A-Za-z]", "", raw)
    result = []
    for line in raw.splitlines():
        # Keep launch diagnostics; exclude environment dumps, URLs and credential lines.
        if re.search(r"(?i)token|authorization|password|secret|api.?key|https?://", line):
            continue
        for value, label in replacements:
            if value:
                line = line.replace(value, label)
        if line.strip():
            result.append(line[:1000])
    return "\n".join(result[-100:])[-20000:] + "\n"


def accessibility_snapshot(root):
    result = []
    for node in walk(root):
        result.append({"role": node.getRoleName(), "name": (node.name or "")[:160],
                       "showing": visible(node)})
        if len(result) == 80:
            break
    return result


def contains_scene(prompt, scene):
    """Whether every saved line of a scene is in the prompt, whole, exact and in order.

    The page saves one block per line, so other text (block identities, revisions
    and kinds) may stand between two lines but never inside one.
    """
    position = 0
    for _, text in scene:
        start = prompt.find('\n' + text + '\n', position)
        if start < 0:
            return False
        position = start + len(text) + 1
    return True


class FixtureProvider(BaseHTTPRequestHandler):
    """Explicit localhost HTTP fixture; the application's real provider client consumes SSE."""
    records = []
    records_lock = threading.Lock()
    planning = []  # Shared by every provider: each planning request and its answer.
    settles = None  # A (scene, facts) pair for planning to record, or nothing.

    def log_message(self, *args):
        pass

    def contains_expected_context(self, user, kind):
        raise NotImplementedError('Each check states the exact saved text its prompts must contain')

    def response_text(self, kind):
        return PROPOSED_TEXT if kind == 'preview' else GENERATED_TEXT

    def finish_planning(self, body):
        """Answer the planning run before a scene's prose, which is the request with tools.

        The first call may record what the scene settles; the next one finishes.
        Planning is kept apart from the prose records and takes no accepted slot.
        """
        if body.get('stream') is True or 'tools' not in body:
            return False
        first = not any(message.get('role') == 'tool' for message in body.get('messages', []))
        if first and self.settles:
            name, arguments = 'record_facts', {'scene': self.settles[0], 'facts': self.settles[1]}
        else:
            name, arguments = 'finish', {'summary': 'Planned.'}
        with self.records_lock:
            self.planning.append({'offered': [tool['function']['name'] for tool in body['tools']],
                                  'answer': name, 'real_model': False})
        call = {'id': 'fixture', 'type': 'function',
                'function': {'name': name, 'arguments': json.dumps(arguments)}}
        data = json.dumps({'choices': [{'message': {'content': None, 'tool_calls': [call]},
                                        'finish_reason': 'tool_calls'}]}).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)
        return True

    def do_GET(self):
        if self.path != '/v1/models':
            self.send_error(404)
            return
        data = json.dumps({'data': [{'id': 'authoring-http-fixture'}]}).encode()
        self.send_response(200)
        self.send_header('Content-Type', 'application/json')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        size = int(self.headers.get('Content-Length', '0'))
        if self.path != '/v1/chat/completions' or not 0 < size <= 512_000:
            self.send_error(400)
            return
        body = json.loads(self.rfile.read(size))
        if self.finish_planning(body):
            return
        messages = body.get('messages', [])
        system = next((m['content'] for m in messages if m.get('role') == 'system'), '')
        user = next((m['content'] for m in messages if m.get('role') == 'user'), '')
        preview = 'targeted screenplay update' in system
        kind = 'preview' if preview else 'generation'
        record = {'kind': kind,
                  'contains_exact_expected_context': self.contains_expected_context(user, kind),
                  'stream': body.get('stream') is True,
                  'real_model': False}
        # ThreadingHTTPServer must admit and record each decision atomically.
        # Rejected attempts remain evidence but cannot consume an accepted slot.
        with self.records_lock:
            accepted = [r for r in self.records if r.get('accepted') is True]
            record['accepted'] = (not any(r['kind'] == kind for r in accepted)
                                  and len(accepted) < 2 and record['stream']
                                  and record['contains_exact_expected_context'])
            self.records.append(record)
        if not record['accepted']:
            self.send_error(422, 'Qualification prompt did not contain exact authored context')
            return
        text = self.response_text(kind)
        parts = [text[:len(text)//2], text[len(text)//2:]]
        data = ''.join('data: ' + json.dumps({'choices': [{'delta': {'content': part}}]})
                       + '\n\n' for part in parts).encode() + b'data: [DONE]\n\n'
        self.send_response(200)
        self.send_header('Content-Type', 'text/event-stream')
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def require_accepted_preview(records):
    """Fail closed unless the latest fixture request was an accepted preview."""
    latest = records[-1] if records else None
    if not latest or latest['kind'] != 'preview' or latest.get('accepted') is not True:
        raise RuntimeError('Preview did not reach the production HTTP provider client')


def require_planned_scene():
    """A scene can be written without a plan, so a skipped or failed one must not pass unseen."""
    calls = FixtureProvider.planning
    if not calls or calls[-1]['answer'] != 'finish' or not all(
            {'record_facts', 'finish'} <= set(call['offered']) for call in calls):
        raise RuntimeError('The scene was not planned to the end before its prose')


def query(database, sql, parameters=()):
    with sqlite3.connect(database.as_uri() + '?mode=ro', uri=True, timeout=2) as conn:
        if not conn.execute("SELECT 1 FROM sqlite_master WHERE name='script_blocks'").fetchone():
            return []
        return conn.execute(sql, parameters).fetchall()


def blocks(database, node_id):
    """Every saved line of one scene, in script order."""
    return [Block(*row) for row in query(database,
        'SELECT b.id,b.text,b.updated_event_id,s.start_ms,s.end_ms,b.block_kind '
        'FROM script_blocks b JOIN script_segments s ON s.id=b.segment_id '
        'WHERE s.source_node_id=? AND b.deleted_event_id IS NULL '
        'AND s.deleted_event_id IS NULL ORDER BY b.sort_order,b.id', (node_id,))]


def saved_scene(database, node_id):
    return [(block.kind, block.text) for block in blocks(database, node_id)]


def wait_saved(description, database, node_id, scene):
    """Automatic saving finished with exactly this scene: same lines, kinds and order."""
    return wait_for(description, lambda: blocks(database, node_id)
                    if saved_scene(database, node_id) == list(scene) else None)


def press(*keys):
    command('xdotool', 'key', '--clearmodifiers', *keys)


def window_geometry(window):
    return {key: int(value) for key, value in (line.split('=', 1) for line in
        command('xdotool', 'getwindowgeometry', '--shell', window).splitlines())}


def toggle(application, label):
    return find(application, lambda n: n.getRole() == pyatspi.ROLE_TOGGLE_BUTTON and n.name == label)


def click_toggle(application, label, window):
    """Workspace, sidebar and panel switches are toggle buttons."""
    click_control(wait_for('switch ' + label, lambda: toggle(application, label)), window)


def open_project(application, window, name):
    """Open one project from the start page's list of scripts."""
    def opened():
        if toggle(application, 'Scene details'):
            return True
        # Vite first renders HTML, then loads/hydrates the client controls.
        # A click before hydration has no handler, so retry only this button
        # until the workspace is visible, within the same deadline.
        button = find(application, lambda n: n.getRole() == pyatspi.ROLE_PUSH_BUTTON
                      and button_label_matches(n.name, name, prefix=True))
        if button:
            click_control(button, window)
        time.sleep(0.75)
        return False
    wait_for('project workspace', opened)


def connect_provider(application, window):
    click_toggle(application, 'AI', window)
    reveal_button(application, 'Save & Connect', window)
    wait_for('connected provider fixture', lambda: find(application,
        lambda n: text_of(n).strip() == 'Saved. The AI is ready.'))


def timeline_clip(application, name):
    """The timeline exposes each clip as its own toggle button, named by the clip."""
    return reveal(application, lambda n: n.getRole() == pyatspi.ROLE_TOGGLE_BUTTON and n.name == name)


def open_scene_details(application, window):
    if not toggle(application, 'Scene details').getState().contains(pyatspi.STATE_PRESSED):
        click_toggle(application, 'Scene details', window)


def select_clip(application, window, name):
    click_control(wait_for('timeline clip ' + name, lambda: timeline_clip(application, name)), window)
    open_scene_details(application, window)
    wait_for('scene details for ' + name, lambda: reveal(application,
        lambda n: n.getRole() == pyatspi.ROLE_HEADING and n.name == name))


def generate_scene(application, window):
    """Press the one AI writing button; its label says what the AI would write."""
    def ready():
        section = reveal(application, lambda n: n.name == 'AI writing')
        return reveal(section, lambda n: n.getRole() == pyatspi.ROLE_PUSH_BUTTON
                      and n.getState().contains(pyatspi.STATE_ENABLED)) if section else None
    click_control(wait_for('enabled AI writing control', ready), window)


def open_disclosure(application, window, label, content):
    """Open a closed disclosure; never toggle one whose content is already there."""
    if not reveal(application, content):
        click_control(wait_for('disclosure ' + label,
            lambda: reveal(application, lambda n: n.name == label)), window)
    return wait_for('content of ' + label, lambda: reveal(application, content))


def open_proposals(application, window):
    return open_disclosure(application, window, 'Story changes and facts',
                           lambda n: n.name == 'Screenplay update proposals')


def review_cause(application, window, cause):
    """The selected scene's own review notice names this changed input."""
    def listed():
        notice = reveal(application, lambda n: n.name == 'Screenplay needs review')
        item = next((n for n in walk(notice) if n.getRole() == pyatspi.ROLE_LIST_ITEM
                     and any(cause in text_of(part) for part in walk(n))), None) if notice else None
        if item:
            item.queryComponent().scrollTo(pyatspi.SCROLL_ANYWHERE)
        return item if item and visible(item) else None
    return wait_for('review cause ' + cause, listed)


def choose_input_change(application, window, cause):
    """Pick which changed input the update answers, by typing in the focused list."""
    def chosen():
        # The list's accessible name is its label followed by the selected option.
        control = reveal(application, lambda n: n.getRole() == pyatspi.ROLE_COMBO_BOX
                         and n.name.startswith('Input change'))
        if control is None or control.name.startswith('Input change ' + cause):
            return control
        control.queryComponent().grabFocus()
        time.sleep(1.2)  # A list starts a new search only after a pause.
        subprocess.run(['xdotool', 'type', '--clearmodifiers', '--delay', '15', cause], check=True, timeout=20)
        return None
    return wait_for('selected input change ' + cause, chosen)


def review_cleared(application):
    application.clear_cache()
    return not any(n.name == 'Screenplay needs review' for n in walk(application))


def screenplay_page(application):
    application.clear_cache()
    return next((n for n in walk(application) if n.name == 'Screenplay'
                 and n.getState().contains(pyatspi.STATE_EDITABLE)), None)


def page_lines(application):
    """Each paragraph of the page, as (accessible, exact text), in script order."""
    page = screenplay_page(application)
    # A line that ends in a newline is drawn with one extra break, so that the
    # caret can stand below it. That break is not part of the text.
    return [(n, text_of(n).removesuffix('\n')) for n in page
            if n.getRole() == pyatspi.ROLE_PARAGRAPH] if page else []


def page_shows(application, texts):
    """The page has exactly these consecutive lines."""
    lines, texts = [text for _, text in page_lines(application)], list(texts)
    return any(lines[start:start + len(texts)] == texts for start in range(len(lines)))


def focus_line(application, window, description, locate):
    """Put the caret in one line of the page with a real click on that line."""
    def located():
        node = locate()
        if node is None:
            return None
        node.queryComponent().scrollTo(pyatspi.SCROLL_ANYWHERE)
        node.clear_cache()
        rect = node.queryComponent().getExtents(pyatspi.XY_SCREEN)
        left, top, right, bottom = writing_area(application, window)
        # A line under the footer or sidebar can still count as showing.
        return node if top <= rect[1] and rect[1] + rect[3] <= bottom else None
    node = wait_for(description, located)
    # Click the words: a line that ends in breaks is taller than its words.
    words = text_of(node).rstrip()
    rect = list(node.queryText().getRangeExtents(0, len(words), pyatspi.XY_SCREEN)) if words else None
    click_control(node, window, rect)
    wait_for('caret on the page', lambda: screenplay_page(application).getState()
             .contains(pyatspi.STATE_FOCUSED))


def line_with(application, text):
    found = [node for node, value in page_lines(application) if value == text]
    if len(found) > 1:
        raise RuntimeError('Ambiguous page line: ' + repr(text))
    return found[0] if found else None


def unwritten_line(application, scene_name):
    """The empty line under an unwritten scene's own label."""
    page = screenplay_page(application)
    children = list(page) if page else []
    found = [after for label, after in zip(children, children[1:])
             if label.getRole() != pyatspi.ROLE_PARAGRAPH and text_of(label) == scene_name
             and after.getRole() == pyatspi.ROLE_PARAGRAPH]
    if len(found) > 1:
        raise RuntimeError('Ambiguous unwritten scene: ' + repr(scene_name))
    return found[0] if found else None


def type_line(text):
    """Real key events. Shift+Return breaks a line inside one screenplay element."""
    for index, part in enumerate(text.split('\n')):
        if index:
            press('shift+Return')
        if part:
            subprocess.run(['xdotool', 'type', '--clearmodifiers', '--delay', '15', part],
                           check=True, timeout=20)


def write_scene(application, window, scene_name, scene):
    """Write an unwritten scene as a writer does: Enter for a line, Tab for a character."""
    focus_line(application, window, 'unwritten scene ' + scene_name,
               lambda: unwritten_line(application, scene_name))
    for index, (kind, text) in enumerate(scene):
        if index:
            press('Return')
        if kind == 'character':
            press('Tab')
        type_line(text)
    wait_for('exact typed scene on the page',
             lambda: page_shows(application, [text for _, text in scene]))


def rewrite_line(application, window, before, after):
    """Select the words of one line with the keyboard and type others; its breaks stay."""
    words = after.rstrip('\n')
    if after[len(words):] != before[len(before.rstrip('\n')):]:
        raise RuntimeError('A rewritten line keeps its trailing breaks')
    focus_line(application, window, 'page line ' + repr(before), lambda: line_with(application, before))
    press('Home')
    press('shift+End')
    type_line(words)
    wait_for('exact rewritten line on the page', lambda: line_with(application, after) is not None)


def add_line(application, window, after, text):
    """Press Enter at the end of one line and write a new one there."""
    focus_line(application, window, 'page line ' + repr(after), lambda: line_with(application, after))
    press('End')
    press('Return')
    type_line(text)
    wait_for('exact new line on the page', lambda: page_shows(application, [after, text]))


def undo_to(application, window, texts, absent):
    """Undo with the keyboard until these lines are back and the undone line is gone."""
    for _ in range(40):
        if page_shows(application, texts) and line_with(application, absent) is None:
            return
        press('ctrl+z')
        time.sleep(0.15)
    raise RuntimeError('Undo did not restore the earlier page text')


def writing_area(application, window):
    """Screen bounds of the page viewport: between its two neighbours, toolbar and footer."""
    geometry = window_geometry(window)
    page = tuple(screenplay_page(application).queryComponent().getExtents(pyatspi.XY_SCREEN))
    footer = find(application, lambda n: n.getRole() == pyatspi.ROLE_COMBO_BOX and n.name == 'Element')
    toolbar = toggle(application, 'Scene details')
    if footer is None or toolbar is None:
        raise RuntimeError('Page toolbar or footer is missing')
    top = toolbar.queryComponent().getExtents(pyatspi.XY_SCREEN)
    bottom = footer.queryComponent().getExtents(pyatspi.XY_SCREEN)
    return (max(page[0], geometry['X']), top[1] + top[3],
            min(page[0] + page[2], geometry['X'] + geometry['WIDTH']), bottom[1])


def inside_writing_area(rect, frame):
    x, y, width, height = rect
    left, top, right, bottom = frame
    return width > 0 and height > 0 and left <= x and top <= y and x + width <= right and y + height <= bottom


def readable_lines(application, window, texts):
    """Scroll to a passage and require every line's glyphs inside the page viewport."""
    texts = list(texts)
    def observed():
        lines = page_lines(application)
        start = next((i for i in range(len(lines))
                      if [text for _, text in lines[i:i + len(texts)]] == texts), None)
        if start is None:
            return None
        passage = lines[start:start + len(texts)]
        passage[-1][0].queryComponent().scrollTo(pyatspi.SCROLL_ANYWHERE)
        passage[0][0].queryComponent().scrollTo(pyatspi.SCROLL_ANYWHERE)
        frame = writing_area(application, window)
        ranges = {text: list(node.queryText().getRangeExtents(0, len(text.rstrip()), pyatspi.XY_SCREEN))
                  for node, text in passage}
        if not all(visible(node) and inside_writing_area(ranges[text], frame) for node, text in passage):
            return None
        return {'bounds': list(frame), 'saved_text_ranges': ranges}
    return wait_for('every saved line readable on the page', observed)


def bible_field(application, window, name, value):
    """Open one Bible entry in the sidebar and find its editable field by exact value."""
    def field():
        return reveal(application, lambda n: n.getState().contains(pyatspi.STATE_EDITABLE)
                      and n.name != 'Screenplay' and text_of(n) == value)
    if not toggle(application, 'Bible').getState().contains(pyatspi.STATE_PRESSED):
        click_toggle(application, 'Bible', window)
        click_control(wait_for(name + ' Bible entry', lambda: reveal(application,
            lambda n: n.getRole() == pyatspi.ROLE_PUSH_BUTTON
            and button_label_matches(n.name, name, prefix=True))), window)
    return wait_for('Bible field ' + value, field)


def type_text(node, window, text):
    click_control(node, window)
    def focused():
        node.clear_cache()
        return node.getState().contains(pyatspi.STATE_FOCUSED)
    wait_for('native text focus', focused)
    command('xdotool', 'key', '--clearmodifiers', 'ctrl+a')
    # xdotool type omitted literal LF bytes in the observed native capture.
    # Use real Return events for each newline, including consecutive blank lines.
    lines = text.split('\n')
    for index, line in enumerate(lines):
        if line:
            subprocess.run(['xdotool', 'type', '--clearmodifiers', '--delay', '10', line],
                           check=True, timeout=20)
        if index < len(lines) - 1:
            command('xdotool', 'key', '--clearmodifiers', 'Return')
    def exact_typed_text():
        node.clear_cache()
        actual = text_of(node)
        observation = {'field': (node.name or '')[:120],
                       'expected_length': len(text), 'actual_text': actual[:1000],
                       'exact': actual == text}
        if not TYPED_TEXT_OBSERVATIONS or TYPED_TEXT_OBSERVATIONS[-1] != observation:
            if len(TYPED_TEXT_OBSERVATIONS) < 20:
                TYPED_TEXT_OBSERVATIONS.append(observation)
        return actual == text
    wait_for('exact typed text', exact_typed_text)


def reveal(application, predicate):
    """Standard AT-SPI scrolling; input is still native X11, never injected JS."""
    application.clear_cache()
    node = next((n for n in walk(application) if predicate(n)), None)
    if node:
        node.queryComponent().scrollTo(pyatspi.SCROLL_ANYWHERE)
    return node if node and visible(node) else None


def reveal_button(application, label, window):
    last = []
    def settled():
        node = reveal(application, lambda n: n.getRole() == pyatspi.ROLE_PUSH_BUTTON
                      and n.getState().contains(pyatspi.STATE_ENABLED) and n.name == label)
        # A panel that is still loading can grow and push the button out again.
        last.append(bounds(node) if node else None)
        return node if node and last[-2:] == [last[-1]] * 2 else None
    click_control(wait_for('reachable button ' + label, settled), window)


class NativeRun:
    """One launched application with its fixture project and its evidence file."""

    def __init__(self, label, output, evidence):
        self.label = label
        self.output = output
        self.evidence = evidence
        self.started = time.monotonic()
        self.fixture = self.database = self.process = self.application = self.window = None

    def write_evidence(self):
        (self.output / 'capture-evidence.json').write_text(json.dumps(self.evidence, indent=2) + '\n')

    def checkpoint(self, stage):
        self.evidence['stage'] = stage
        self.evidence['checkpoints'].append({'stage': stage,
            'utc': datetime.now(timezone.utc).isoformat(timespec='milliseconds'),
            'elapsed_seconds': round(time.monotonic() - self.started, 3)})
        self.write_evidence()
        print(f'{self.label} checkpoint: {stage}', flush=True)

    def capture(self, name):
        pid = int(command('xdotool', 'getwindowpid', self.window))
        if (self.process.poll() is not None or pid != self.evidence['window_pid']
                or os.getpgid(pid) != self.process.pid):
            raise RuntimeError('Native window ownership changed')
        digest = capture_native_window(self.window, self.output / name, screen_read=True)
        self.evidence.setdefault('captures', []).append({'file': name, 'sha256': digest,
            'window_id': int(self.window), 'pid': pid,
            'utc': datetime.now(timezone.utc).isoformat(timespec='milliseconds')})

    def owned_window(self):
        if self.process.poll() is not None:
            raise RuntimeError('Launcher exited: ' + str(self.process.returncode))
        found = subprocess.run(['xdotool', 'search', '--onlyvisible', '--name', '^Eidetic$'],
                               capture_output=True, text=True, timeout=5)
        for candidate in found.stdout.splitlines():
            pid = int(command('xdotool', 'getwindowpid', candidate))
            if os.getpgid(pid) == self.process.pid:
                return candidate, pid
        return None

    def launch(self, environment, raw_log):
        global NATIVE_WINDOW_PID
        with raw_log.open('w') as stream:
            self.process = subprocess.Popen(['./launcher.sh', '--run'], env=environment,
                stdout=stream, stderr=subprocess.STDOUT, start_new_session=True)
        self.window, pid = wait_for('owned native window', self.owned_window)
        NATIVE_WINDOW_PID = pid
        self.evidence.update(window_id=int(self.window), window_pid=pid,
            application_binary_sha256=file_hash(Path(f'/proc/{pid}/exe')))
        self.application = wait_for('native accessibility app', lambda: next((app for app in
            pyatspi.Registry.getDesktop(0) if app.get_process_id() == pid), None))

    def open_project(self):
        # The project folder is the title with its spaces replaced.
        open_project(self.application, self.window, self.database.parent.name.replace('_', ' '))

    def stop(self):
        if self.process is None:
            return
        try:
            os.killpg(self.process.pid, signal.SIGTERM)
            self.process.wait(timeout=5)
        except (ProcessLookupError, subprocess.TimeoutExpired):
            try:
                os.killpg(self.process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass


def isolated_environment(state_root):
    """The app and the fixture see only this run's state, never the user's projects."""
    environment = os.environ.copy()
    environment['EIDETIC_LAUNCHER_STATE_ROOT'] = str(state_root)
    for suffix in ('CACHE', 'CONFIG', 'DATA', 'STATE'):
        directory = state_root / 'dev' / ('xdg-' + suffix.lower())
        directory.mkdir(parents=True, exist_ok=True)
        environment['XDG_' + suffix + '_HOME'] = str(directory)
    environment.update(NO_AT_BRIDGE='0', GTK_MODULES='atk-bridge')
    return environment


@contextmanager
def native_run(label, name, fixture, provider, **facts):
    """Prepare the fixture project, launch the desktop app, and always record how it ended.

    `name` labels the state directory and the failure capture. The caller sets
    `evidence['status']` once everything it protects has been observed.
    """
    # The workflow verifies that this exact commit's application source is what runs.
    source = os.environ.get('EIDETIC_CAPTURE_SOURCE')
    if not source:
        raise SystemExit('An exact frozen EIDETIC_CAPTURE_SOURCE is required')
    repo = Path.cwd()
    output = Path(os.environ['EIDETIC_CAPTURE_DIR'])
    output.mkdir(parents=True, exist_ok=True)
    state_root = Path(os.environ['RUNNER_TEMP']) / f'eidetic-{name}-state'
    state_root.mkdir(parents=True, exist_ok=True)
    raw_log = state_root / 'app-private.log'
    environment = isolated_environment(state_root)
    # A busy machine can hold one reply back for seconds. Wait for it instead of
    # retrying, so that a window that has really stopped still fails the check.
    Atspi.set_timeout(10000, 10000)
    run = NativeRun(label, output, {'status': 'failed', 'application_source_sha': source,
        'qualification_sha': command('git', 'rev-parse', 'HEAD'),
        'interaction_route': 'Real Tauri; AT-SPI geometry/scroll and X11 input',
        'provider': 'synthetic localhost HTTP/SSE fixture through production provider client',
        'real_model_quality_qualified': False, **facts, 'checkpoints': []})
    server = ThreadingHTTPServer(('127.0.0.1', 18080), provider)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        run.checkpoint('prepare the project through public services')
        run.fixture = json.loads(subprocess.check_output(
            [str(repo / 'target/debug/examples' / fixture)], env=environment, text=True, timeout=60))
        run.database = Path(run.fixture.get('project_path') or run.fixture['path']).resolve()
        run.environment = environment
        run.checkpoint('launch real desktop')
        run.launch(environment, raw_log)
        yield run
    except Exception as error:
        run.evidence['failure'] = type(error).__name__ + ': ' + str(error)[:1000]
        if run.application is not None:
            try:
                run.evidence['accessibility_snapshot'] = accessibility_snapshot(run.application)
                run.evidence['page_lines'] = [text[:200] for _, text in page_lines(run.application)][:60]
            except Exception as snapshot_error:
                run.evidence['accessibility_snapshot_error'] = type(snapshot_error).__name__
            try:
                run.capture(f'eidetic-{name}-failure.png')
            except Exception as capture_error:
                run.evidence['failure_capture_error'] = type(capture_error).__name__
        raise
    finally:
        run.stop()
        server.shutdown()
        server.server_close()
        run.evidence.update(provider_calls=provider.records, planning_calls=provider.planning,
            typed_text_observations=TYPED_TEXT_OBSERVATIONS,
            accessibility_retired_object_polls=ACCESSIBILITY_RETIREMENTS)
        raw = raw_log.read_text(errors='replace') if raw_log.exists() else 'No app launch log.'
        (output / 'app-sanitized.log').write_text(sanitized_log(raw, [
            (str(repo), '<workspace>'), (str(state_root), '<capture-state>'),
            (os.environ.get('RUNNER_TEMP'), '<runner-temp>')]))
        run.write_evidence()
