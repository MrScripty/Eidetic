"""Stdlib-only HTTP fixture regressions, not native GUI qualification.

Only the driver import's unavailable accessibility modules are stubbed. These
tests exercise its real localhost HTTP handler and evidence guard, never main().
"""
from concurrent.futures import ThreadPoolExecutor
from http.client import HTTPConnection
from http.server import ThreadingHTTPServer
import importlib.util
import json
from pathlib import Path
import sys
import threading
from types import ModuleType
import unittest
from unittest.mock import patch


def load_driver():
    """Load fixture helpers without installing or exercising native libraries."""
    repository = ModuleType('gi.repository')
    repository.Atspi = ModuleType('Atspi')
    repository.GLib = ModuleType('GLib')
    modules = {'pyatspi': ModuleType('pyatspi'), 'gi': ModuleType('gi'),
               'gi.repository': repository}
    path = Path(__file__).with_name('qualify-screenplay-authoring.py')
    spec = importlib.util.spec_from_file_location('qualify_screenplay_authoring', path)
    driver = importlib.util.module_from_spec(spec)
    with patch.dict(sys.modules, modules):
        spec.loader.exec_module(driver)
    return driver


driver = load_driver()


def shown(scene):
    """A scene as a prompt shows it: every saved line whole, on its own lines."""
    return ''.join(f'\n{text}\n' for _, text in scene)


class FixtureProviderTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = ThreadingHTTPServer(('127.0.0.1', 0), driver.AuthoringProvider)
        cls.thread = threading.Thread(
            target=cls.server.serve_forever, kwargs={'poll_interval': 0.01}, daemon=True)
        cls.thread.start()

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()
        cls.thread.join(timeout=2)

    def setUp(self):
        driver.AuthoringProvider.records.clear()

    def post(self, kind, context=None, stream=True):
        """Send production-shaped prompts to the actual HTTP fixture handler."""
        expected = {'generation': shown(driver.ui.MANUAL), 'preview': shown(driver.EDITED)}
        if context is None:
            context = expected[kind]
        system = 'Make a targeted screenplay update.' if kind == 'preview' else 'Write a scene.'
        body = {'stream': stream, 'messages': [
            {'role': 'system', 'content': system},
            {'role': 'user', 'content': context},
        ]}
        connection = HTTPConnection(*self.server.server_address, timeout=5)
        try:
            connection.request('POST', '/v1/chat/completions', json.dumps(body),
                               {'Content-Type': 'application/json'})
            response = connection.getresponse()
            return response.status, response.getheader('Content-Type'), response.read().decode()
        finally:
            connection.close()

    def test_happy_path_streams_exact_fixture_text_and_records_acceptance(self):
        expected = {'generation': driver.ui.GENERATED_TEXT,
                    'preview': driver.ui.PROPOSED_TEXT}
        for kind, text in expected.items():
            with self.subTest(kind=kind):
                status, content_type, body = self.post(kind)
                self.assertEqual(status, 200)
                self.assertEqual(content_type, 'text/event-stream')
                events = body.strip().split('\n\n')
                self.assertEqual(events[-1], 'data: [DONE]')
                actual = ''.join(json.loads(event.removeprefix('data: '))
                                 ['choices'][0]['delta']['content'] for event in events[:-1])
                self.assertEqual(actual, text)
                self.assertEqual(driver.AuthoringProvider.records[-1], {
                    'kind': kind, 'contains_exact_expected_context': True,
                    'stream': True, 'real_model': False, 'accepted': True,
                })
        driver.ui.require_accepted_preview(driver.AuthoringProvider.records)

    def test_rejected_context_does_not_consume_kind_or_two_acceptance_limit(self):
        for kind in ('generation', 'preview'):
            with self.subTest(kind=kind):
                self.assertEqual(self.post(kind, context='Incorrect context')[0], 422)
                self.assertEqual(self.post(kind)[0], 200)
        records = driver.AuthoringProvider.records
        self.assertEqual(len(records), 4)
        self.assertEqual([r['accepted'] for r in records], [False, True] * 2)
        self.assertEqual([r['contains_exact_expected_context'] for r in records],
                         [False, True] * 2)
        driver.ui.require_accepted_preview(records)

    def test_non_streaming_requests_are_rejected_without_poisoning_valid_retry(self):
        for stream in (False, 1, 'true', None):
            with self.subTest(stream=stream):
                self.assertEqual(self.post('generation', stream=stream)[0], 422)
                self.assertIs(driver.AuthoringProvider.records[-1]['accepted'], False)
                self.assertIs(driver.AuthoringProvider.records[-1]['stream'], False)
                self.assertIs(driver.AuthoringProvider.records[-1]['contains_exact_expected_context'], True)
        self.assertEqual(self.post('generation')[0], 200)
        self.assertEqual(len(driver.AuthoringProvider.records), 5)
        self.assertIs(driver.AuthoringProvider.records[-1]['accepted'], True)

    def test_planning_is_answered_apart_from_the_prose_records(self):
        provider = driver.AuthoringProvider
        provider.planning.clear()
        tools = [{'function': {'name': name}} for name in ('look_up', 'record_facts', 'finish')]
        def plan(messages):
            connection = HTTPConnection(*self.server.server_address, timeout=5)
            connection.request('POST', '/v1/chat/completions',
                               json.dumps({'stream': False, 'tools': tools, 'messages': messages}),
                               {'Content-Type': 'application/json'})
            reply = json.loads(connection.getresponse().read())
            connection.close()
            return reply['choices'][0]['message']['tool_calls'][0]['function']
        with self.assertRaisesRegex(RuntimeError, 'not planned to the end'):
            driver.ui.require_planned_scene()
        with patch.object(provider, 'settles', ('S2', [{'about': 'Mara'}])):
            first = plan([{'role': 'user', 'content': 'Plan'}])
            self.assertEqual((first['name'], json.loads(first['arguments'])),
                             ('record_facts', {'scene': 'S2', 'facts': [{'about': 'Mara'}]}))
            with self.assertRaisesRegex(RuntimeError, 'not planned to the end'):
                driver.ui.require_planned_scene()
            self.assertEqual(plan([{'role': 'tool', 'content': 'Saved'}])['name'], 'finish')
        driver.ui.require_planned_scene()
        self.assertEqual(plan([{'role': 'user', 'content': 'Plan'}])['name'], 'finish')
        self.assertEqual(provider.records, [])

    def test_accepted_kind_duplicates_stay_rejected_and_preserved(self):
        for kind in ('generation', 'preview'):
            with self.subTest(kind=kind):
                self.assertEqual(self.post(kind)[0], 200)
                self.assertEqual(self.post(kind)[0], 422)
        records = driver.AuthoringProvider.records
        self.assertEqual([r['accepted'] for r in records], [True, False] * 2)
        self.assertTrue(all(r['contains_exact_expected_context'] for r in records))
        with self.assertRaisesRegex(RuntimeError, 'production HTTP provider client'):
            driver.ui.require_accepted_preview(records)

    def test_rejected_preview_cannot_qualify_without_an_accepted_preview(self):
        self.assertEqual(self.post('preview', context=shown(driver.ui.MANUAL))[0], 422)
        with self.assertRaisesRegex(RuntimeError, 'production HTTP provider client'):
            driver.ui.require_accepted_preview(driver.AuthoringProvider.records)
        self.assertEqual(self.post('preview')[0], 200)
        driver.ui.require_accepted_preview(driver.AuthoringProvider.records)

    def test_preview_guard_requires_explicit_acceptance_on_latest_record(self):
        invalid_records = ([], [{'kind': 'preview'}],
                           [{'kind': 'preview', 'accepted': False}],
                           [{'kind': 'preview', 'accepted': 1}],
                           [{'kind': 'generation', 'accepted': True}],
                           [{'kind': 'preview', 'accepted': True},
                            {'kind': 'generation', 'accepted': True}])
        for records in invalid_records:
            with self.subTest(records=records):
                with self.assertRaisesRegex(RuntimeError, 'production HTTP provider client'):
                    driver.ui.require_accepted_preview(records)
        driver.ui.require_accepted_preview([{'kind': 'preview', 'accepted': True}])

    def test_concurrent_duplicates_accept_only_one_request(self):
        with ThreadPoolExecutor(max_workers=6) as pool:
            statuses = list(pool.map(lambda _: self.post('generation')[0], range(6)))
        self.assertEqual(sorted(statuses), [200] + [422] * 5)
        records = driver.AuthoringProvider.records
        self.assertEqual(len(records), 6)
        self.assertEqual(sum(r['accepted'] for r in records), 1)


if __name__ == '__main__':
    unittest.main()
