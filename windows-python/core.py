"""Python desktop policy and provider code. No network runs on import."""
import pathlib
import re
import shutil
import sys
import tempfile
import threading

VERSION = '0.2.0'
PLAYER_CLIENT = 'visionos'
MAX_AUDIO = 64 * 1024 * 1024
SELECTOR = 'bestaudio[acodec^=opus][ext=webm]/bestaudio[acodec^=mp4a][ext=m4a]/bestaudio[acodec^=mp4a][ext=mp4]'
VALID_ID = re.compile(r'^[A-Za-z0-9_-]{11}$')
LOCAL_EXTENSIONS = {'.m4a', '.mp3', '.wav', '.flac', '.ogg', '.webm'}

class SafeLog:
    """Keep only fixed categories, never the provider's messages."""
    def __init__(self): self.codes = []
    def observe(self, message):
        text = str(message).lower()
        patterns = [
            ('provider_sign_in_or_bot_challenge', ('sign in', 'sign-in', 'not a bot', 'captcha', 'login required')),
            ('ytdlp_format_unavailable', ('requested format is not available',)),
            ('ytdlp_images_only', ('only images are available for download',)),
            ('ytdlp_sabr_reported', ('youtube is forcing sabr streaming',)),
            ('ytdlp_formats_missing_url', ('formats have been skipped as they are missing a url',)),
            ('ytdlp_formats_require_token', ('formats require a gvs po token',)),
            ('ytdlp_js_challenge_failed', ('signature solving failed', 'n challenge solving failed')),
        ]
        for code, needles in patterns:
            if any(needle in text for needle in needles) and code not in self.codes: self.codes.append(code)
    def debug(self, message): self.observe(message)
    def warning(self, message): self.observe(message)
    def error(self, message): self.observe(message)

class Cancelled(Exception): pass
class ProviderError(Exception):
    def __init__(self, codes):
        self.codes = codes or ['source_unavailable']
        super().__init__(', '.join(self.codes))

class Provider:
    def __init__(self, deno_path):
        self.deno_path = pathlib.Path(deno_path)
        self.blocked = threading.Event()
        self.lock = threading.Lock()
    def options(self, log):
        return {'quiet': True, 'verbose': True, 'no_warnings': False, 'logger': log,
                'noplaylist': True, 'cachedir': False, 'proxy': '', 'socket_timeout': 15,
                'retries': 0, 'fragment_retries': 0, 'extractor_retries': 0,
                'remote_components': [], 'js_runtimes': {'deno': {'path': str(self.deno_path)}},
                'extractor_args': {'youtube': {'player_client': [PLAYER_CLIENT]}, 'youtube-ejs': {'jitless': ['true']}},
                'check_formats': False}
    def _run(self, func):
        # Serialize yt-dlp operations and stop the entire session on a challenge.
        with self.lock:
            if self.blocked.is_set(): raise ProviderError(['provider_sign_in_or_bot_challenge'])
            log = SafeLog()
            try:
                import yt_dlp
                from yt_dlp.globals import plugin_dirs
                plugin_dirs.value = []
                return func(yt_dlp, log)
            except Cancelled: raise
            except ProviderError as e:
                if 'provider_sign_in_or_bot_challenge' in e.codes or 'provider_sign_in_or_bot_challenge' in log.codes: self.blocked.set()
                raise
            except Exception:
                if 'provider_sign_in_or_bot_challenge' in log.codes: self.blocked.set()
                raise ProviderError(log.codes) from None
    def search(self, query, cancel):
        query = query.strip()
        if not query or len(query) > 200: raise ProviderError(['invalid_search'])
        if cancel.is_set(): raise Cancelled()
        def run(yt_dlp, log):
            opts = self.options(log); opts.update({'extract_flat': True, 'skip_download': True, 'playlistend': 20})
            with yt_dlp.YoutubeDL(opts) as ydl: result = ydl.extract_info('ytsearch20:' + query, download=False)
            if cancel.is_set(): raise Cancelled()
            if 'provider_sign_in_or_bot_challenge' in log.codes: self.blocked.set(); raise ProviderError(log.codes)
            items=[]
            for item in (result or {}).get('entries') or []:
                if not isinstance(item, dict) or not VALID_ID.fullmatch(str(item.get('id', ''))): continue
                items.append({'id': item['id'], 'title': str(item.get('title') or 'Untitled')[:200],
                              'artist': str(item.get('channel') or item.get('uploader') or '')[:150]})
            return items
        return self._run(run)
    def download(self, video_id, cancel):
        if not VALID_ID.fullmatch(video_id): raise ProviderError(['invalid_video_id'])
        if not self.deno_path.is_file(): raise ProviderError(['deno_missing'])
        def run(yt_dlp, log):
            if cancel.is_set(): raise Cancelled()
            directory = tempfile.mkdtemp(prefix='aysha-python-audio-')
            def progress(data):
                if cancel.is_set(): raise Cancelled()
                if (data.get('total_bytes') or data.get('total_bytes_estimate') or 0) > MAX_AUDIO or (data.get('downloaded_bytes') or 0) > MAX_AUDIO:
                    raise ProviderError(['audio_size_limit'])
            try:
                opts = self.options(log); opts.update({'format': SELECTOR, 'outtmpl': str(pathlib.Path(directory) / 'audio.%(ext)s'),
                    'max_filesize': MAX_AUDIO, 'progress_hooks': [progress], 'nopart': False})
                with yt_dlp.YoutubeDL(opts) as ydl:
                    info = ydl.extract_info('https://www.youtube.com/watch?v=' + video_id, download=True)
                    filename = pathlib.Path(ydl.prepare_filename(info))
                if 'provider_sign_in_or_bot_challenge' in log.codes: self.blocked.set(); raise ProviderError(log.codes)
                if cancel.is_set(): raise Cancelled()
                if not filename.is_file() or filename.parent != pathlib.Path(directory) or filename.stat().st_size > MAX_AUDIO:
                    raise ProviderError(['audio_download_invalid'])
                return str(filename), directory
            except BaseException:
                shutil.rmtree(directory, ignore_errors=True)
                raise
        return self._run(run)

def default_deno():
    base = pathlib.Path(sys.executable).parent if getattr(sys, 'frozen', False) else pathlib.Path(__file__).resolve().parent
    return base / 'deno.exe'

def local_files(folder):
    path = pathlib.Path(folder)
    if not path.is_dir(): raise OSError('folder unavailable')
    tracks=[]
    with __import__('os').scandir(path) as entries:
        for i, entry in enumerate(entries):
            if i >= 5000 or len(tracks) >= 500: break
            if entry.is_file(follow_symlinks=False) and pathlib.Path(entry.name).suffix.lower() in LOCAL_EXTENSIONS:
                tracks.append((pathlib.Path(entry.name).stem[:200], str(path / entry.name)))
    return sorted(tracks, key=lambda x: x[0].casefold())
