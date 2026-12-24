"""Check the shared driver's reading of pages, prompts and saved data without a window."""
import importlib.util
import os
from pathlib import Path
import sqlite3
import sys
import tempfile
from types import ModuleType, SimpleNamespace
import unittest
from unittest.mock import patch

repository = ModuleType('gi.repository')
repository.Atspi = ModuleType('Atspi')
repository.GLib = ModuleType('GLib')
pyatspi = ModuleType('pyatspi')
pyatspi.ROLE_PARAGRAPH, pyatspi.STATE_EDITABLE, pyatspi.STATE_SHOWING = 'paragraph', 'editable', 'showing'
spec = importlib.util.spec_from_file_location('native_driver', Path(__file__).with_name('native_driver.py'))
ui = importlib.util.module_from_spec(spec)
with patch.dict(sys.modules, {'pyatspi': pyatspi, 'gi': ModuleType('gi'), 'gi.repository': repository}):
    spec.loader.exec_module(ui)


class Node:
    """The parts of a native accessible that the page helpers read."""
    def __init__(self, role, text='', name='', children=(), states=('showing',)):
        self.role, self.text, self.name, self.children, self.states = role, text, name, children, states

    def __iter__(self):
        return iter(self.children)

    def getRole(self):
        return self.role

    def getState(self):
        return SimpleNamespace(contains=lambda state: state in self.states)

    def queryText(self):
        return SimpleNamespace(characterCount=len(self.text), getText=lambda start, end: self.text[start:end])

    def clear_cache(self):
        pass


def page(*children):
    return Node('application', children=[Node('entry', name='Screenplay', children=children,
                                              states=('showing', 'editable'))])


class PromptEvidenceTests(unittest.TestCase):
    def test_a_scene_counts_only_when_every_line_is_whole_exact_and_in_order(self):
        lines = [text for _, text in ui.MANUAL]
        def prompt(texts):
            return 'Header\n' + ''.join(f'--- block ---\n{text}\n\n' for text in texts)
        self.assertTrue(ui.contains_scene(prompt(lines), ui.MANUAL))
        for wrong in ([*lines[:1], *lines[2:]], lines[::-1], [lines[0], lines[1] + ' Later.', *lines[2:]],
                      [lines[0], lines[1].replace('red', 'blue'), *lines[2:]], lines[:-1]):
            with self.subTest(wrong=wrong):
                self.assertFalse(ui.contains_scene(prompt(wrong), ui.MANUAL))


class PageTests(unittest.TestCase):
    def test_page_lines_drop_only_the_break_drawn_after_a_final_newline(self):
        application = page(Node('section', 'Opening'), Node('paragraph', 'Rain.\n\n'), Node('paragraph', 'ELI'))
        self.assertEqual([text for _, text in ui.page_lines(application)], ['Rain.\n', 'ELI'])

    def test_page_shows_needs_consecutive_exact_lines(self):
        application = page(*(Node('paragraph', text) for text in ('One', 'Two', 'Three')))
        self.assertTrue(ui.page_shows(application, ['Two', 'Three']))
        for wrong in (['One', 'Three'], ['Two', 'One'], ['Tw'], ['Three', 'Four']):
            with self.subTest(wrong=wrong):
                self.assertFalse(ui.page_shows(application, wrong))

    def test_a_repeated_line_is_refused_instead_of_guessed(self):
        application = page(Node('paragraph', 'Rain.'), Node('paragraph', 'Rain.'))
        with self.assertRaisesRegex(RuntimeError, 'Ambiguous page line'):
            ui.line_with(application, 'Rain.')

    def test_unwritten_line_belongs_to_its_own_scene_label(self):
        first, second = Node('paragraph', 'Write one line'), Node('paragraph', 'Write one line')
        application = page(Node('section', 'A'), first, Node('section', 'B'), second)
        self.assertIs(ui.unwritten_line(application, 'B'), second)
        self.assertIsNone(ui.unwritten_line(application, 'C'))

    def test_undo_stops_with_an_error_when_the_text_never_returns(self):
        application = page(Node('paragraph', 'Draft'))
        with patch.object(ui, 'press') as press, patch.object(ui.time, 'sleep'):
            with self.assertRaisesRegex(RuntimeError, 'Undo did not restore'):
                ui.undo_to(application, 'window', ['Original'], absent='Draft')
        self.assertEqual(press.call_count, 40)

    def test_text_outside_the_page_viewport_is_not_readable(self):
        frame = (280, 180, 1114, 568)
        self.assertTrue(ui.inside_writing_area((300, 200, 250, 12), frame))
        for rect in [(279, 200, 250, 12), (1000, 200, 250, 12), (300, 170, 250, 12), (300, 560, 250, 12), (300, 200, 0, 12)]:
            with self.subTest(rect=rect):
                self.assertFalse(ui.inside_writing_area(rect, frame))


class SavedSceneTests(unittest.TestCase):
    def test_saved_scene_reads_current_lines_in_order_and_ignores_deleted_ones(self):
        with tempfile.TemporaryDirectory() as directory:
            database = Path(directory) / 'story.sqlite'
            connection = sqlite3.connect(database)
            connection.executescript('''
                CREATE TABLE script_segments(id TEXT, source_node_id TEXT, start_ms INTEGER, end_ms INTEGER, deleted_event_id TEXT);
                CREATE TABLE script_blocks(id TEXT, segment_id TEXT, block_kind TEXT, text TEXT, sort_order INTEGER, updated_event_id TEXT, deleted_event_id TEXT);
                INSERT INTO script_segments VALUES('s', 'scene', 0, 1000, NULL), ('t', 'other', 0, 1000, NULL);
                INSERT INTO script_blocks VALUES('b', 's', 'dialogue', 'Second', 2, 'r2', NULL), ('a', 's', 'character', 'ELI', 1, 'r1', NULL),
                    ('gone', 's', 'action', 'Old', 0, 'r0', 'deleted'), ('c', 't', 'action', 'Elsewhere', 0, 'r3', NULL);
            ''')
            connection.commit()
            connection.close()
            self.assertEqual(ui.saved_scene(database, 'scene'), [('character', 'ELI'), ('dialogue', 'Second')])
            self.assertEqual(ui.blocks(database, 'scene')[0], ('a', 'ELI', 'r1', 0, 1000, 'character'))


class IsolationTests(unittest.TestCase):
    def test_app_data_and_settings_stay_inside_the_run_directory(self):
        with tempfile.TemporaryDirectory() as directory, patch.dict(os.environ, {'XDG_DATA_HOME': '/home/writer/.local/share'}):
            environment = ui.isolated_environment(Path(directory))
            for name in ('EIDETIC_LAUNCHER_STATE_ROOT', 'XDG_CACHE_HOME', 'XDG_CONFIG_HOME', 'XDG_DATA_HOME', 'XDG_STATE_HOME'):
                self.assertTrue(environment[name].startswith(directory), name)

    def test_a_run_without_a_verified_source_commit_never_starts(self):
        with patch.dict(os.environ, {'EIDETIC_CAPTURE_SOURCE': ''}), patch.object(ui.subprocess, 'Popen') as launch:
            with self.assertRaisesRegex(SystemExit, 'EIDETIC_CAPTURE_SOURCE'):
                with ui.native_run('Any', 'any', 'fixture', ui.FixtureProvider):
                    self.fail('The run must not start')
        launch.assert_not_called()


if __name__ == '__main__':
    unittest.main()
