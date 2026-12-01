"""Aysha Music: early, separate Python Windows desktop candidate."""
import concurrent.futures
import pathlib
import shutil
import sys
import threading
from PySide6.QtCore import QObject, QUrl, Signal
from PySide6.QtMultimedia import QAudioOutput, QMediaPlayer
from PySide6.QtWidgets import (QApplication, QHBoxLayout, QVBoxLayout, QMainWindow,
    QWidget, QPushButton, QLabel, QLineEdit, QListWidget, QFileDialog,
    QStackedWidget, QSlider, QPlainTextEdit, QDialog)
from PySide6.QtCore import Qt
from core import Provider, ProviderError, Cancelled, default_deno, local_files, VERSION, PLAYER_CLIENT

STYLE = '''
QWidget { background: #110e13; color: #f4eef2; font-family: Segoe UI; font-size: 14px; }
QPushButton { background:#302630; border:0; border-radius:8px; padding:10px 16px; }
QPushButton:hover { background:#553541; } QPushButton:disabled { color:#70636e; }
QLineEdit, QListWidget, QPlainTextEdit { background:#211b22; border:1px solid #392d38; border-radius:8px; padding:10px; }
QListWidget::item { padding:11px; border-bottom:1px solid #392d38; }
QListWidget::item:selected { background:#68364a; }
QLabel#brand { color:#f86982; font-size:25px; font-weight:bold; }
QLabel#heading { font-size:28px; font-weight:bold; }
QLabel#muted { color:#b3a4af; }
QSlider::groove:horizontal { height:4px; background:#51434d; }
QSlider::sub-page:horizontal { background:#f86982; }
QSlider::handle:horizontal { background:#f86982; width:12px; margin:-4px 0; border-radius:6px; }
'''

class Bridge(QObject):
    result = Signal(int, str, object)

class Window(QMainWindow):
    def __init__(self):
        super().__init__()
        self.setWindowTitle('Aysha Music — Python desktop candidate')
        self.resize(1100, 750); self.setMinimumSize(650, 500)
        self.provider = Provider(default_deno()); self.executor = concurrent.futures.ThreadPoolExecutor(max_workers=2)
        self.bridge = Bridge(); self.bridge.result.connect(self.finished)
        self.generation = 0; self.cancel = threading.Event(); self.active_temp = None
        self.events = []; self.results = []; self.files = []; self.local_folder = None; self.current_title = ''
        self.audio = QAudioOutput(); self.player = QMediaPlayer(); self.player.setAudioOutput(self.audio)
        self.player.errorOccurred.connect(self.media_error); self.player.positionChanged.connect(self.update_position)
        self.player.durationChanged.connect(self.update_duration); self.player.playbackStateChanged.connect(self.update_state)
        root=QWidget(); self.setCentralWidget(root); vertical=QVBoxLayout(root)
        top=QHBoxLayout(); brand=QLabel('♪  AYSHA MUSIC'); brand.setObjectName('brand'); top.addWidget(brand); top.addStretch()
        top.addWidget(QLabel('YOUR MUSIC, YOUR MOMENT')); vertical.addLayout(top)
        middle=QHBoxLayout(); nav=QVBoxLayout(); self.pages=QStackedWidget()
        for label, page in [('Home', self.home_page()), ('Search', self.search_page()), ('Your library', self.library_page()), ('Settings', self.settings_page())]:
            index=self.pages.addWidget(page); button=QPushButton(label); button.clicked.connect(lambda checked=False, i=index: self.pages.setCurrentIndex(i)); nav.addWidget(button)
        nav.addStretch(); dedication=QLabel('Made with ❤️ for Aysha — with love, from Afzal'); dedication.setWordWrap(True); dedication.setObjectName('muted'); nav.addWidget(dedication)
        middle.addLayout(nav, 1); middle.addWidget(self.pages, 5); vertical.addLayout(middle, 1)
        self.now=QLabel('Nothing playing'); self.now.setWordWrap(True); self.status=QLabel('Choose local audio or search for music.'); self.status.setObjectName('muted'); self.status.setWordWrap(True)
        controls=QHBoxLayout(); self.play_button=QPushButton('Play / Pause'); self.play_button.clicked.connect(self.toggle); controls.addWidget(self.play_button)
        stop=QPushButton('Stop'); stop.clicked.connect(self.stop); controls.addWidget(stop)
        self.time=QLabel('0:00 / --:--'); controls.addWidget(self.time); controls.addStretch()
        self.seek=QSlider(Qt.Orientation.Horizontal); self.seek.setRange(0, 0); self.seek.sliderMoved.connect(self.player.setPosition)
        vertical.addWidget(self.now); vertical.addWidget(self.status); vertical.addWidget(self.seek); vertical.addLayout(controls)
        self.setStyleSheet(STYLE)
    def header(self, title, subtitle):
        page=QWidget(); layout=QVBoxLayout(page); heading=QLabel(title); heading.setObjectName('heading'); layout.addWidget(heading)
        sub=QLabel(subtitle); sub.setObjectName('muted'); sub.setWordWrap(True); layout.addWidget(sub); return page, layout
    def home_page(self):
        page, layout=self.header('Music feels better here.', 'A fresh Python desktop candidate. Choose a local song or search for music.')
        layout.addStretch(); return page
    def search_page(self):
        page, layout=self.header('Search music', 'Online audio may be unavailable if the provider does not return a playable stream.')
        row=QHBoxLayout(); self.query=QLineEdit(); self.query.setPlaceholderText('Search songs and artists'); self.query.returnPressed.connect(self.search)
        button=QPushButton('Search'); button.clicked.connect(self.search); row.addWidget(self.query); row.addWidget(button); layout.addLayout(row)
        self.search_list=QListWidget(); self.search_list.itemDoubleClicked.connect(self.play_search); layout.addWidget(self.search_list)
        button=QPushButton('Play selected'); button.clicked.connect(self.play_search); layout.addWidget(button); return page
    def library_page(self):
        page, layout=self.header('Your library', 'Open a file or choose a folder. Your music is never modified or deleted.')
        row=QHBoxLayout(); open_file=QPushButton('Open audio file…'); open_file.clicked.connect(self.open_file); row.addWidget(open_file)
        folder=QPushButton('Choose folder…'); folder.clicked.connect(self.choose_folder); row.addWidget(folder)
        refresh=QPushButton('Refresh'); refresh.clicked.connect(self.refresh_folder); row.addWidget(refresh); layout.addLayout(row)
        self.local_list=QListWidget(); self.local_list.itemDoubleClicked.connect(self.play_local_selected); layout.addWidget(self.local_list)
        play=QPushButton('Play selected'); play.clicked.connect(self.play_local_selected); layout.addWidget(play); return page
    def settings_page(self):
        page, layout=self.header('Settings', 'This Python candidate keeps no automatic updates and has separate Windows app data.')
        label=QLabel('Diagnostics'); label.setObjectName('heading'); layout.addWidget(label)
        info=QLabel('Reports contain fixed error categories only. Review before sharing.'); info.setWordWrap(True); layout.addWidget(info)
        show=QPushButton('View error report'); show.clicked.connect(self.report); layout.addWidget(show); layout.addStretch(); return page
    def begin(self, kind, task):
        self.cancel.set(); self.cancel=threading.Event(); self.generation += 1
        token=self.generation; cancel=self.cancel
        future=self.executor.submit(task, cancel)
        def done(f):
            try: payload=('ok', f.result())
            except Cancelled: payload=('cancelled', None)
            except ProviderError as e: payload=('error', e.codes)
            except Exception: payload=('error', ['operation_failed'])
            if cancel.is_set() and kind=='download' and payload[0]=='ok':
                shutil.rmtree(payload[1][1], ignore_errors=True); payload=('cancelled', None)
            try: self.bridge.result.emit(token, kind, payload)
            except RuntimeError:
                if kind=='download' and payload[0]=='ok': shutil.rmtree(payload[1][1], ignore_errors=True)
        future.add_done_callback(done)
    def search(self):
        query=self.query.text().strip()
        if not query or len(query)>200: self.status.setText('Enter a search of 1–200 characters.'); return
        self.status.setText('Searching…'); self.begin('search', lambda cancel: self.provider.search(query, cancel))
    def play_search(self, *args):
        row=self.search_list.currentRow()
        if row<0 or row>=len(self.results): return
        track=self.results[row]; self.clear_media(); self.status.setText('Preparing audio… this may take time and use data.')
        self.current_title=track['title']; self.begin('download', lambda cancel: self.provider.download(track['id'], cancel))
    def finished(self, token, kind, payload):
        status, value=payload
        if token!=self.generation:
            if kind=='download' and status=='ok': shutil.rmtree(value[1], ignore_errors=True)
            return
        if status=='cancelled': return
        if status=='error':
            self.events.append((kind, value)); self.events=self.events[-10:]
            if 'provider_sign_in_or_bot_challenge' in value: self.status.setText('The provider requires sign-in or a bot check. Online requests have stopped for this session.')
            elif 'ytdlp_images_only' in value: self.status.setText('The source returned images but no audio. Local files can still play.')
            else: self.status.setText('Could not prepare this request. See Settings → View error report.')
            return
        if kind=='search':
            self.results=value; self.search_list.clear()
            for track in value: self.search_list.addItem(track['title'] + ('  ·  ' + track['artist'] if track['artist'] else ''))
            self.status.setText(f'{len(value)} results. Select a song to play.' if value else 'No songs found.')
        elif kind=='download':
            path, self.active_temp=value; self.start_file(path, self.current_title)
    def open_file(self):
        path,_=QFileDialog.getOpenFileName(self,'Open audio file','','Audio files (*.m4a *.mp3 *.wav *.flac *.ogg *.webm);;All files (*)')
        if path: self.play_local(path)
    def choose_folder(self):
        path=QFileDialog.getExistingDirectory(self,'Choose music folder')
        if path: self.local_folder=path; self.refresh_folder()
    def refresh_folder(self):
        if not self.local_folder: return
        try: self.files=local_files(self.local_folder)
        except OSError: self.status.setText('Could not read this folder.'); return
        self.local_list.clear()
        for title,_ in self.files: self.local_list.addItem(title)
        self.status.setText(f'{len(self.files)} local audio files found.')
    def play_local_selected(self, *args):
        row=self.local_list.currentRow()
        if 0<=row<len(self.files): self.play_local(self.files[row][1])
    def play_local(self, path):
        self.cancel.set(); self.generation+=1; self.clear_media(); self.start_file(path, pathlib.Path(path).stem)
    def clear_media(self):
        self.player.stop(); self.player.setSource(QUrl())
        if self.active_temp: shutil.rmtree(self.active_temp, ignore_errors=True); self.active_temp=None
    def start_file(self, path, title):
        self.current_title=title; self.now.setText(title); self.player.setSource(QUrl.fromLocalFile(path)); self.player.play(); self.status.setText('Opening audio…')
    def toggle(self):
        if self.player.playbackState()==QMediaPlayer.PlaybackState.PlayingState: self.player.pause()
        elif not self.player.source().isEmpty(): self.player.play()
    def stop(self):
        self.cancel.set(); self.generation+=1; self.clear_media(); self.now.setText('Nothing playing'); self.status.setText('Stopped.')
    def media_error(self, error, message):
        if error!=QMediaPlayer.Error.NoError:
            self.events.append(('local or downloaded playback', ['audio_decode_or_output_failed'])); self.events=self.events[-10:]
            self.status.setText('Windows could not play this audio format or access the output device.')
    def update_state(self, state):
        if state==QMediaPlayer.PlaybackState.PlayingState: self.status.setText('Playing.')
        elif state==QMediaPlayer.PlaybackState.PausedState: self.status.setText('Paused.')
    @staticmethod
    def clock(ms): return f'{max(0, ms)//60000}:{(max(0, ms)//1000)%60:02}'
    def update_position(self, position):
        if not self.seek.isSliderDown(): self.seek.setValue(position)
        duration=self.player.duration(); self.time.setText(self.clock(position)+' / '+(self.clock(duration) if duration>0 else '--:--'))
    def update_duration(self, duration): self.seek.setRange(0, max(0, duration)); self.update_position(self.player.position())
    def report(self):
        lines=[f'Aysha Music Python Windows diagnostic report\nApp version: {VERSION}\nOnline source: Python yt-dlp ({PLAYER_CLIENT} client)\nNetwork route: direct (proxy disabled)']
        for i,(kind,codes) in enumerate(self.events,1): lines.append(f'{i}. Operation: {kind}\nError codes: '+', '.join(codes))
        lines.append('Privacy: no song names, local paths, URLs, credentials or raw provider messages are intentionally included. Review before sharing.')
        text='\n\n'.join(lines); dialog=QDialog(self); dialog.setWindowTitle('Diagnostic report'); dialog.resize(650,450)
        layout=QVBoxLayout(dialog); view=QPlainTextEdit(); view.setReadOnly(True); view.setPlainText(text); layout.addWidget(view)
        copy=QPushButton('Copy report'); copy.clicked.connect(lambda: QApplication.clipboard().setText(text)); layout.addWidget(copy)
        close=QPushButton('Close'); close.clicked.connect(dialog.accept); layout.addWidget(close); dialog.exec()
    def closeEvent(self, event):
        self.cancel.set(); self.generation+=1; self.clear_media(); self.executor.shutdown(wait=False, cancel_futures=True); super().closeEvent(event)

if __name__=='__main__':
    app=QApplication(sys.argv); window=Window(); window.show(); sys.exit(app.exec())
