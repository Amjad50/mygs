#!/usr/bin/env python3
"""Uploads the phone app's bundle to Google Play and puts it on a track: play_upload.py BUNDLE --notes FILE [--track alpha]

Uses the Android Publisher API with a service account's key file, which only its owner may read. The key is never printed and
never on a command line. Nothing is visible to anybody before the last step, the commit; --check stops right before it.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

PACKAGE = 'app.mygamestation.phone'
SITE = 'https://androidpublisher.googleapis.com'
SCOPE = 'https://www.googleapis.com/auth/androidpublisher'
KEY = Path('~/.config/mygs-signing/google-play.json')
NOTES_LIMIT = 500  # Google Play's limit for the notes of one language


class PlayError(Exception):
    pass


def read_key(path):
    path = path.expanduser()
    if path.stat().st_mode & 0o077:
        raise PlayError(f'{path} can be read by others; run chmod 600 on it')
    return json.loads(path.read_text())


def signed_claim(key, now):
    def part(value):
        return base64.urlsafe_b64encode(value).rstrip(b'=')

    claim = {'iss': key['client_email'], 'scope': SCOPE, 'aud': key['token_uri'], 'iat': now, 'exp': now + 3600}
    body = b'.'.join(part(json.dumps(piece).encode()) for piece in ({'alg': 'RS256', 'typ': 'JWT'}, claim))
    with tempfile.NamedTemporaryFile() as text:
        text.write(body)
        text.flush()
        # The private key goes in on stdin, so it is in no other file and in no process list.
        signature = subprocess.run(['openssl', 'dgst', '-sha256', '-sign', '/dev/stdin', text.name], input=key['private_key'].encode(),
                                   check=True, capture_output=True).stdout
    return (body + b'.' + part(signature)).decode()


def send(method, url, data=None, headers=None, timeout=60):
    request = urllib.request.Request(url, data=data, headers=headers or {}, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as reply:
            return json.loads(reply.read() or b'{}')
    except urllib.error.HTTPError as error:
        with error:
            text = error.read().decode(errors='replace')
        try:
            text = json.loads(text)['error']
            text = text['message'] if isinstance(text, dict) else text
        except (ValueError, KeyError, TypeError):
            pass
        raise PlayError(f'{method} {urllib.parse.urlsplit(url).path}: {error.code} {text}') from None


class Play:
    def __init__(self, key, site=SITE, package=PACKAGE):
        grant = {'grant_type': 'urn:ietf:params:oauth:grant-type:jwt-bearer', 'assertion': signed_claim(key, int(time.time()))}
        token = send('POST', key['token_uri'], urllib.parse.urlencode(grant).encode())['access_token']
        self.headers = {'Authorization': f'Bearer {token}'}
        self.path = f'/androidpublisher/v3/applications/{package}/edits'
        self.site = site
        self.edit = self.call('POST', '', {})['id']

    def call(self, method, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        return send(method, f'{self.site}{self.path}{path}', data, self.headers | {'Content-Type': 'application/json'})

    def upload(self, bundle):
        data = bundle.read_bytes()
        made = send('POST', f'{self.site}/upload{self.path}/{self.edit}/bundles?uploadType=media', data,
                    self.headers | {'Content-Type': 'application/octet-stream'}, timeout=600)
        if made['sha256'] != hashlib.sha256(data).hexdigest():
            raise PlayError('Google Play received a different file; nothing was published')
        return made['versionCode']

    def tracks(self):
        return [track['track'] for track in self.call('GET', f'/{self.edit}/tracks').get('tracks', [])]

    def release(self, track, code, name, notes, status):
        self.call('PUT', f'/{self.edit}/tracks/{track}', {'track': track, 'releases': [{
            'name': name, 'versionCodes': [str(code)], 'status': status, 'releaseNotes': [{'language': 'en-US', 'text': notes}]}]})

    def commit(self, review):
        # Without this, Google Play may send everything that waits in Play Console for review, such as the store page.
        self.call('POST', f'/{self.edit}:commit' + ('' if review else '?changesNotSentForReview=true'))

    def drop(self):
        self.call('DELETE', f'/{self.edit}')


def publish(play, bundle, track, notes, check=False, review=False):
    """Returns the version code and the status it got: `completed`, or `draft` while Google Play takes nothing else."""
    known = play.tracks()
    if track not in known:
        raise PlayError(f'no track {track}; there are {", ".join(known) or "none"}')
    code = play.upload(bundle)
    name = f'{code} ({bundle.stem.removeprefix("mygs-phone-")})'
    if check:
        play.release(track, code, name, notes, 'draft')
        play.call('POST', f'/{play.edit}:validate')
        play.drop()
        return code, 'checked only'
    try:
        play.release(track, code, name, notes, 'completed')
        play.commit(review)
        return code, 'completed'
    except PlayError as error:
        # An app that Google has not reviewed yet takes only drafts: a person presses the button in Play Console.
        if 'draft' not in str(error).lower():
            raise
    play.release(track, code, name, notes, 'draft')
    play.commit(review)
    return code, 'draft'


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('bundle', type=Path)
    parser.add_argument('--notes', type=Path, required=True, help=f'What is new, at most {NOTES_LIMIT} characters')
    parser.add_argument('--track', default='internal', help='internal (default), alpha for the closed test, or production')
    parser.add_argument('--key', type=Path, default=KEY, help=f'Default: {KEY}')
    parser.add_argument('--check', action='store_true', help='Do everything but the commit, then drop it')
    parser.add_argument('--review', action='store_true', help='Also send what waits in Play Console for review')
    args = parser.parse_args()
    notes = args.notes.read_text().strip()
    if not 0 < len(notes) <= NOTES_LIMIT:
        parser.error(f'The notes have {len(notes)} characters; Google Play takes 1 to {NOTES_LIMIT}')
    try:
        code, status = publish(Play(read_key(args.key)), args.bundle, args.track, notes, args.check, args.review)
    except PlayError as error:
        raise SystemExit(f'play_upload: {error}') from None
    print(f'{args.bundle.name}: version code {code} on {args.track}, {status}')


if __name__ == '__main__':
    main()
