"""Create an isolated audit snapshot while other QA work uses core-audit."""
from pathlib import Path
import re, shutil
root = Path(__file__).resolve().parents[2]
source = root / 'target/core-audit'
dest = root / 'target/next-audit'
(dest / 'src').mkdir(parents=True, exist_ok=True)
for path in (root / 'src').glob('*.rs'):
    shutil.copy2(path, dest / 'src' / path.name)
for name in ['Cargo.toml', 'Cargo.lock']:
    shutil.copy2(source / name, dest / name)
manifest = (dest / 'Cargo.toml').read_text('utf-8')
# Keep the library/bin names, but avoid the other audit crate's Windows .exe lock.
manifest = re.sub(r'(?m)^version = "[^"]+"', 'version = "0.6.7-next"', manifest, count=1)
(dest / 'Cargo.toml').write_text(manifest, encoding='utf-8')
sync = (source / 'sync.sh').read_text('utf-8')
mods = re.findall(r'audit_\w+\.rs', next(line for line in sync.splitlines() if '> src/main.rs' in line))
with (dest / 'src/main.rs').open('a', encoding='utf-8') as out:
    for name in mods:
        out.write('\n' + (source / name).read_text('utf-8'))
for name, target in re.findall(r'cat (\w+\.rs) >> (src/\w+\.rs)', sync):
    with (dest / target).open('a', encoding='utf-8') as out:
        out.write('\n' + (source / name).read_text('utf-8'))
print('Created isolated audit snapshot')
