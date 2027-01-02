"""Copy installed distribution license files into a distributable directory."""
from importlib import metadata
from pathlib import Path
import shutil
import sys

out = Path(sys.argv[1])
for name in ('PySide6', 'PySide6-Addons', 'PySide6-Essentials', 'shiboken6', 'yt-dlp', 'yt-dlp-ejs', 'pyinstaller', 'brotli', 'certifi', 'mutagen', 'pycryptodomex', 'requests', 'urllib3', 'websockets', 'charset-normalizer', 'idna', 'altgraph', 'packaging', 'pefile', 'pyinstaller-hooks-contrib', 'pywin32-ctypes'):
    try: dist=metadata.distribution(name)
    except metadata.PackageNotFoundError: continue
    for item in dist.files or []:
        filename=str(item).lower()
        if ('license' not in filename and 'copying' not in filename and 'notice' not in filename) or filename.endswith('/'):
            continue
        source=Path(dist.locate_file(item))
        if source.is_file():
            target=out/name/Path(str(item)).name
            target.parent.mkdir(parents=True,exist_ok=True)
            if not target.exists(): shutil.copyfile(source,target)
