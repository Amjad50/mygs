#!/usr/bin/env python3
"""play_upload against a stand-in for Google Play on this computer; no network and no real key."""
import base64
import hashlib
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
from pathlib import Path
import subprocess
import tempfile
import threading
import unittest

import play_upload

EDITS = f'/androidpublisher/v3/applications/{play_upload.PACKAGE}/edits'


class Google(BaseHTTPRequestHandler):
    def answer(self):
        data = self.rfile.read(int(self.headers.get('Content-Length') or 0))
        server = self.server
        server.seen.append((self.command, self.path, data))
        code, reply = 200, {}
        if self.path == '/token':
            reply = {'access_token': 'pass'}
        elif self.headers.get('Authorization') != 'Bearer pass':
            code, reply = 401, {'error': {'message': 'no pass'}}
        elif self.path == EDITS:
            reply = {'id': '7'}
        elif self.path == f'/upload{EDITS}/7/bundles?uploadType=media':
            reply = {'versionCode': 109, 'sha256': 'other' if server.garble else hashlib.sha256(data).hexdigest()}
        elif self.path == f'{EDITS}/7/tracks':
            reply = {'tracks': [{'track': 'internal'}, {'track': 'alpha'}, {'track': 'production'}]}
        elif self.path.startswith(f'{EDITS}/7/tracks/'):
            server.release = json.loads(data)['releases'][0]
        elif self.path.startswith(f'{EDITS}/7:commit') and server.refusal and server.release['status'] != 'draft':
            code, reply = 400, {'error': {'message': server.refusal}}
        self.send_response(code)
        self.end_headers()
        self.wfile.write(json.dumps(reply).encode())

    do_GET = do_POST = do_PUT = do_DELETE = answer

    def log_message(self, *_):
        pass


class Upload(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.bundle = self.root / 'mygs-phone-1.2.3.aab'
        self.bundle.write_bytes(b'bundle')
        self.google = HTTPServer(('127.0.0.1', 0), Google)
        self.google.seen, self.google.garble, self.google.refusal, self.google.release = [], False, None, None
        threading.Thread(target=self.google.serve_forever, daemon=True).start()
        self.addCleanup(self.google.server_close)
        self.addCleanup(self.google.shutdown)
        self.site = f'http://127.0.0.1:{self.google.server_port}'
        self.private = subprocess.run(['openssl', 'genpkey', '-algorithm', 'RSA', '-pkeyopt', 'rsa_keygen_bits:2048'],
                                      check=True, capture_output=True, text=True).stdout
        self.key = {'client_email': 'robot@example.test', 'private_key': self.private, 'token_uri': f'{self.site}/token'}

    def publish(self, track='alpha', **more):
        return play_upload.publish(play_upload.Play(self.key, self.site), self.bundle, track, 'New.', **more)

    def commits(self):
        return [path for _, path, _ in self.google.seen if ':commit' in path]

    def test_a_bundle_reaches_the_track_with_its_notes(self):
        self.assertEqual(self.publish(), (109, 'completed'))
        self.assertEqual(self.google.release, {'name': '109 (1.2.3)', 'versionCodes': ['109'], 'status': 'completed',
                                               'releaseNotes': [{'language': 'en-US', 'text': 'New.'}]})
        self.assertEqual(self.commits(), [f'{EDITS}/7:commit?changesNotSentForReview=true'])

    def test_only_a_wish_for_a_review_sends_what_waits(self):
        self.publish(review=True)
        self.assertEqual(self.commits(), [f'{EDITS}/7:commit'])

    def test_an_app_without_a_review_gets_a_draft(self):
        self.google.refusal = 'Only releases with status draft may be created on draft app.'
        self.assertEqual(self.publish(), (109, 'draft'))
        self.assertEqual(self.google.release['status'], 'draft')

    def test_any_other_refusal_stops(self):
        self.google.refusal = 'The caller does not have permission'
        with self.assertRaisesRegex(play_upload.PlayError, '400 The caller does not have permission'):
            self.publish()
        self.assertEqual(self.google.release['status'], 'completed')

    def test_a_changed_file_is_never_published(self):
        self.google.garble = True
        with self.assertRaisesRegex(play_upload.PlayError, 'different file'):
            self.publish()
        self.assertEqual(self.commits(), [])

    def test_an_unknown_track_uploads_nothing(self):
        with self.assertRaisesRegex(play_upload.PlayError, 'no track beta; there are internal, alpha, production'):
            self.publish('beta')
        self.assertFalse([path for _, path, _ in self.google.seen if path.startswith('/upload')])

    def test_a_check_commits_nothing_and_cleans_up(self):
        self.assertEqual(self.publish(check=True), (109, 'checked only'))
        self.assertEqual(self.commits(), [])
        self.assertEqual(self.google.seen[-1][:2], ('DELETE', f'{EDITS}/7'))

    def test_the_claim_is_signed_by_the_key(self):
        head, claim, signature = play_upload.signed_claim(self.key, 1000).split('.')
        (self.root / 'text').write_text(f'{head}.{claim}')
        (self.root / 'signature').write_bytes(base64.urlsafe_b64decode(signature + '=='))
        public = subprocess.run(['openssl', 'pkey', '-pubout'], input=self.private, check=True, capture_output=True, text=True).stdout
        (self.root / 'public').write_text(public)
        subprocess.run(['openssl', 'dgst', '-sha256', '-verify', self.root / 'public', '-signature', self.root / 'signature',
                        self.root / 'text'], check=True, capture_output=True)
        claim = json.loads(base64.urlsafe_b64decode(claim + '=='))
        self.assertEqual((claim['iss'], claim['exp']), ('robot@example.test', 4600))

    def test_a_key_that_others_can_read_is_refused(self):
        path = self.root / 'key.json'
        path.write_text(json.dumps(self.key))
        path.chmod(0o644)
        with self.assertRaisesRegex(play_upload.PlayError, 'chmod 600'):
            play_upload.read_key(path)
        path.chmod(0o600)
        self.assertEqual(play_upload.read_key(path), self.key)


if __name__ == '__main__':
    unittest.main()
