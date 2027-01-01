"""A make-believe Navidrome server for the iPhone walk: one album, user and password "test"."""
import hashlib, http.server, io, json, math, re, struct, wave, zlib
from urllib.parse import parse_qs, urlparse

SONGS = [dict(id=f's{i}', title=f'Server Song {i}', artist='Test Band', artistId='ar1', album='Test Album', albumId='al1',
              coverArt='al1', duration=60, track=i, suffix='wav') for i in range(1, 5)]
# One real song, for its lyrics.
SONGS[0].update(title='RATHER LIE', artist='Playboi Carti & The Weeknd', duration=209)
ALBUM = dict(id='al1', name='Test Album', artist='Test Band', artistId='ar1', coverArt='al1', year=2020, songCount=4, duration=240)
ARTIST = dict(id='ar1', name='Test Band', coverArt='al1', albumCount=1)
MIX = dict(id='p1', name='My Mix', songCount=2, duration=120, coverArt='al1')
ANSWERS = {
    'ping': {}, 'scrobble': {},
    'getAlbumList2': {'albumList2': {'album': [ALBUM]}}, 'getPlaylists': {'playlists': {'playlist': [MIX]}},
    'getArtists': {'artists': {'index': [{'name': 'T', 'artist': [ARTIST]}]}},
    'getAlbum': {'album': dict(ALBUM, song=SONGS)}, 'getPlaylist': {'playlist': dict(MIX, entry=SONGS[:2])},
    'getArtist': {'artist': dict(ARTIST, album=[ALBUM])}, 'getTopSongs': {'topSongs': {'song': SONGS}},
    'search3': {'searchResult3': {'song': SONGS, 'album': [ALBUM], 'artist': [ARTIST]}},
}


def tone():
    out = io.BytesIO()
    with wave.open(out, 'wb') as w:
        w.setnchannels(1), w.setsampwidth(2), w.setframerate(22050)
        w.writeframes(b''.join(struct.pack('<h', int(3000 * math.sin(i * 0.1254))) for i in range(22050 * 60)))
    return out.getvalue()


def cover(n=300):
    part = lambda kind, data: struct.pack('>I', len(data)) + kind + data + struct.pack('>I', zlib.crc32(kind + data))
    rows = b''.join(b'\0' + bytes(c for x in range(n) for c in (x * 255 // n, y * 255 // n, 160)) for y in range(n))
    return b'\x89PNG\r\n\x1a\n' + part(b'IHDR', struct.pack('>IIBBBBB', n, n, 8, 2, 0, 0, 0)) + part(b'IDAT', zlib.compress(rows)) + part(b'IEND', b'')


FILES = {'stream': (tone(), 'audio/wav'), 'getCoverArt': (cover(), 'image/png')}


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'

    def do_GET(self):
        url = urlparse(self.path)
        ask = {k: v[0] for k, v in parse_qs(url.query).items()}
        method = url.path.split('/')[-1].replace('.view', '')
        known = ask.get('u') == 'test' and ask.get('t') == hashlib.md5(('test' + ask.get('s', '')).encode()).hexdigest()
        if known and method in FILES:
            body, kind = FILES[method]
            part = re.match(r'bytes=(\d+)-(\d*)', self.headers.get('Range') or '')
            first, last = (int(part[1]), min(int(part[2] or len(body)), len(body) - 1)) if part else (0, len(body) - 1)
            self.send_response(206 if part else 200)
            if part:
                self.send_header('Content-Range', f'bytes {first}-{last}/{len(body)}')
            self.send_header('Accept-Ranges', 'bytes')
            body = body[first:last + 1]
        else:
            song = {'song': next((s for s in SONGS if s['id'] == ask.get('id')), {})}
            inner = dict(ANSWERS.get(method, song), status='ok') if known else dict(status='failed', error=dict(code=40, message='Wrong username or password'))
            body, kind = json.dumps({'subsonic-response': inner}).encode(), 'application/json'
            self.send_response(200)
        self.send_header('Content-Type', kind)
        self.send_header('Content-Length', str(len(body)))
        self.end_headers()
        self.wfile.write(body)


if __name__ == '__main__':
    http.server.ThreadingHTTPServer(('127.0.0.1', 4533), Server).serve_forever()
