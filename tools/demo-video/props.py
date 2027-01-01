"""Files for the filmed folders: plain placeholders, with real pictures."""
import pathlib, sys
from PIL import Image
dl, docs = map(pathlib.Path, sys.argv[1:3]); here = pathlib.Path(__file__).parent / "assets"
n, d = Image.open(here / "night.png").convert("RGB"), Image.open(here / "day.png").convert("RGB")
for i, (im, name) in enumerate([(d, "beach-01.jpg"), (n, "beach-02.jpg"), (d, "team-photo.png"), (n, "screenshot.png")]):
    im.crop((200 * i, 100, 200 * i + 1200, 900)).save(dl / name)
for f, kb in {"boarding-pass.pdf": 184, "invoice-march.pdf": 96, "lease-agreement.pdf": 412, "budget-2027.xlsx": 38, "pitch-deck.pptx": 2210, "meeting-notes.docx": 27,
              "interview.mp3": 8300, "playlist-mix.mp3": 6100, "fonts.zip": 940, "old-installer.exe": 5200}.items():
    (dl / f).write_bytes(b"\0" * kb * 1024)
(docs / "goa-trip.txt").write_text("Trip budget: 42000. Flights, hotel, scooter."); (docs / "house-plan.txt").write_text("Renovation budget and dates."); (docs / "recipes.txt").write_text("Dal, rice, mango.")
