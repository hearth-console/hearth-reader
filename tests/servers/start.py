#!/usr/bin/env python3
"""Starts a Komga and a Kavita, for the tests that read from real servers.

    start.py DIRECTORY    writes comics there, and starts both servers over them
    docker rm --force reader-komga reader-kavita    stops them
"""

import base64
import json
import struct
import subprocess
import sys
import time
import urllib.error
import urllib.request
import zipfile
import zlib
from pathlib import Path

KOMGA_IMAGE = "gotson/komga@sha256:3585021bc37f2a6dd4247c7501c918cf5d760f4e20aaded6cbdc02730369e115"
KAVITA_IMAGE = "jvmilazz0/kavita@sha256:699638256eaf484bb634deb9a68dbf93b9aeb77562bfe2f90c9b57dbdfff2571"
KOMGA = "http://localhost:25600"
KAVITA = "http://localhost:5000"
NAME, EMAIL, PASSWORD = "reader", "reader@example.org", "potion12"

PAGES = 10
ABOUT_MANGA = """<?xml version="1.0"?>
<ComicInfo>
  <Series>Harbour</Series><Number>{number}</Number><Volume>{number}</Volume>
  <Writer>Ada Writer</Writer><Summary>A lighthouse and its keeper.</Summary>
  <Genre>Mystery</Genre><Manga>YesAndRightToLeft</Manga>
</ComicInfo>"""
# How Kavita calls them, each with the only sources of metadata it accepts.
COMIC = {"type": 1, "metadataProvider": 2}
MANGA = {"type": 0, "metadataProvider": 3}
# By library: its directory, its kind, and its books.
LIBRARIES = {
    "Comics": ("comics", COMIC, [f"Orchard/Orchard T{n:02}.cbz" for n in (1, 2, 3)]),
    "Mangas": ("mangas", MANGA, [f"Harbour/Harbour T{n:02}.cbz" for n in (1, 2, 3, 4)]),
    "Webtoons": ("webtoons", MANGA, [f"Tide/Tide Chapter {n}.cbz" for n in (1, 2)]),
}


def picture(width: int, height: int, shade: int) -> bytes:
    """A PNG of one shade of grey."""

    def chunk(kind: bytes, content: bytes) -> bytes:
        checksum = struct.pack(">I", zlib.crc32(kind + content))
        return struct.pack(">I", len(content)) + kind + content + checksum

    header = struct.pack(">IIBBBBB", width, height, 8, 0, 0, 0, 0)
    lines = (b"\0" + bytes([shade]) * width) * height
    content = chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(lines))
    return b"\x89PNG\r\n\x1a\n" + content + chunk(b"IEND", b"")


def write_comics(root: Path) -> None:
    for directory, _, books in LIBRARIES.values():
        for number, book in enumerate(books, 1):
            path = root / directory / book
            path.parent.mkdir(parents=True, exist_ok=True)
            with zipfile.ZipFile(path, "w") as archive:
                for page in range(PAGES):
                    # No two are the same: a server takes those for one book.
                    content = picture(200, 300 + number, 20 * page + len(book))
                    archive.writestr(f"{page + 1:03}.png", content)
                if directory == "mangas":
                    archive.writestr("ComicInfo.xml", ABOUT_MANGA.format(number=number))


def fetch(url: str, body: object = None, **headers: str) -> bytes:
    data = None if body is None else json.dumps(body).encode()
    headers = {name.replace("_", "-"): value for name, value in headers.items()}
    request = urllib.request.Request(url, data, {"Content-Type": "application/json", **headers})
    # It is on this computer, whatever the proxy.
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=30) as answer:
        return answer.read()


def ask(url: str, body: object = None, **headers: str) -> object:
    return json.loads(fetch(url, body, **headers) or "null")


def wait(what: str, is_ready) -> None:
    deadline = time.monotonic() + 90
    while time.monotonic() < deadline:
        try:
            if is_ready():
                return
        except (urllib.error.URLError, OSError):
            pass
        time.sleep(1)
    sys.exit(f"{what} is not ready")


def start(name: str, image: str, port: int, root: Path) -> None:
    command = ["docker", "run", "--detach", "--name", name, "--publish", f"{port}:{port}"]
    subprocess.run([*command, "--volume", f"{root}:/data:ro", image], check=True)


def set_up_komga() -> None:
    wait("Komga", lambda: fetch(f"{KOMGA}/api/v1/claim"))
    ask(f"{KOMGA}/api/v1/claim", {}, X_Komga_Email=EMAIL, X_Komga_Password=PASSWORD)
    login = base64.b64encode(f"{EMAIL}:{PASSWORD}".encode()).decode()
    reader = {"Authorization": f"Basic {login}"}
    choices = {
        "importComicInfoBook": True,
        "importComicInfoSeries": True,
        "importComicInfoCollection": False,
        "importComicInfoReadList": False,
        "importComicInfoSeriesAppendVolume": False,
        "importEpubBook": False,
        "importEpubSeries": False,
        "importMylarSeries": False,
        "importLocalArtwork": False,
        "importBarcodeIsbn": False,
        "scanForceModifiedTime": False,
        "scanInterval": "DISABLED",
        "scanOnStartup": False,
        "scanCbx": True,
        "scanPdf": False,
        "scanEpub": False,
        "scanDirectoryExclusions": [],
        "repairExtensions": False,
        "convertToCbz": False,
        "emptyTrashAfterScan": False,
        "seriesCover": "FIRST",
        "hashFiles": False,
        "hashPages": False,
        "hashKoreader": False,
        "analyzeDimensions": True,
    }
    for name, (directory, _, _) in LIBRARIES.items():
        library = {"name": name, "root": f"/data/{directory}", **choices}
        ask(f"{KOMGA}/api/v1/libraries", library, **reader)

    def is_read() -> bool:
        listed = ask(f"{KOMGA}/api/v1/books/list?unpaged=true", {}, **reader)
        states = [book["media"]["status"] for book in listed["content"]]
        books = sum(len(books) for _, _, books in LIBRARIES.values())
        return len(states) == books and set(states) == {"READY"}

    wait("the library of Komga", is_read)


def set_up_kavita() -> None:
    wait("Kavita", lambda: fetch(f"{KAVITA}/api/health"))
    account = {"username": NAME, "password": PASSWORD, "email": EMAIL}
    token = ask(f"{KAVITA}/api/Account/register", account)["token"]
    reader = {"Authorization": f"Bearer {token}"}
    choices = {
        "id": 0,
        "folderWatchMode": 0,
        "includeInDashboard": True,
        "includeInSearch": True,
        "includeInRecommended": True,
        "manageCollections": True,
        "manageReadingLists": True,
        "allowScrobbling": False,
        "allowMetadataMatching": False,
        "enableMetadata": True,
        "removePrefixForSortName": False,
        "inheritWebLinksFromFirstChapter": False,
        "defaultLanguage": "",
        "fileGroupTypes": [1, 2, 3, 4],
        "libraryFileTypes": [1, 2, 3, 4],
        "excludePatterns": [],
    }
    def is_read() -> bool:
        libraries = ask(f"{KAVITA}/api/Library/libraries", **reader)
        return not any(library["lastScanned"].startswith("0001") for library in libraries)

    for name, (directory, kind, _) in LIBRARIES.items():
        library = {"name": name, "folders": [f"/data/{directory}"], **kind, **choices}
        ask(f"{KAVITA}/api/Library/create", library, **reader)
        # It puts off by minutes what it is asked while it reads another one.
        wait("the library of Kavita", is_read)


def main() -> None:
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    root = Path(sys.argv[1]).resolve()
    write_comics(root)
    start("reader-komga", KOMGA_IMAGE, 25600, root)
    start("reader-kavita", KAVITA_IMAGE, 5000, root)
    set_up_komga()
    set_up_kavita()


if __name__ == "__main__":
    main()
