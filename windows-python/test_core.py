import pathlib
import sys
import tempfile
import threading
import types
import unittest
from unittest.mock import patch
import core

class CoreTests(unittest.TestCase):
    def test_privacy_categories_and_no_raw_messages(self):
        log=core.SafeLog(); log.warning('SECRET https://example.invalid/token Some web client https formats have been skipped as they are missing a URL. YouTube is forcing SABR streaming')
        self.assertIn('ytdlp_sabr_reported',log.codes); self.assertIn('ytdlp_formats_missing_url',log.codes)
        self.assertNotIn('SECRET',str(log.codes)); self.assertNotIn('example.invalid',str(log.codes))
    def test_only_explicit_folder_and_supported_extensions(self):
        with tempfile.TemporaryDirectory() as folder:
            p=pathlib.Path(folder); (p/'b.MP3').write_bytes(b'x'); (p/'a.m4a').write_bytes(b'x'); (p/'skip.mp4').write_bytes(b'x'); (p/'nested').mkdir(); (p/'nested'/'x.mp3').write_bytes(b'x')
            self.assertEqual([t[0] for t in core.local_files(folder)],['a','b'])
    def test_options_no_proxy_no_plugin_or_client_rotation(self):
        opts=core.Provider('deno.exe').options(core.SafeLog())
        self.assertEqual(opts['proxy'],'');self.assertEqual(opts['remote_components'],[])
        self.assertEqual(opts['retries'],0);self.assertEqual(opts['extractor_args']['youtube']['player_client'],['visionos'])
        self.assertNotIn('postprocessors',opts);self.assertNotIn('bestvideo',core.SELECTOR)
    def test_bad_ids_and_cancellation_need_no_network(self):
        provider=core.Provider('not-present.exe'); cancel=threading.Event()
        with self.assertRaises(core.ProviderError): provider.download('../bad',cancel)
        cancel.set()
        with self.assertRaises(core.Cancelled): provider.search('hello',cancel)
    def test_challenge_latches_without_raw_content(self):
        provider=core.Provider('deno.exe')
        class FakeYDL:
            def __init__(self, options): self.options=options
            def __enter__(self): return self
            def __exit__(self,*args): pass
            def extract_info(self,*args,**kwargs):
                self.options['logger'].warning('Sign in to confirm not a bot SECRET URL')
                raise ValueError('private')
        fake=types.ModuleType('yt_dlp');fake.YoutubeDL=FakeYDL
        globals_module=types.ModuleType('yt_dlp.globals');globals_module.plugin_dirs=types.SimpleNamespace(value=['default'])
        with patch.dict(sys.modules,{'yt_dlp':fake,'yt_dlp.globals':globals_module}):
            with self.assertRaises(core.ProviderError) as e: provider.search('test',threading.Event())
            self.assertEqual(e.exception.codes,['provider_sign_in_or_bot_challenge']);self.assertTrue(provider.blocked.is_set())
            with self.assertRaises(core.ProviderError): provider.search('other',threading.Event())

if __name__=='__main__': unittest.main()
