"""Print one sha256 over every file (path + content) under the given directories."""
import hashlib, pathlib, sys

h = hashlib.sha256()
for root in sys.argv[1:]:
    for p in sorted(pathlib.Path(root).rglob("*")):
        if p.is_file() and p.name != ".DS_Store":
            h.update(str(p).encode() + b"\0" + p.read_bytes())
print(h.hexdigest())
