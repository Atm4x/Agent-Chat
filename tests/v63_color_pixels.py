"""Compare exact opaque chart pixels in the recorded native 1400px screenshots."""
from collections import Counter
from pathlib import Path
from PIL import Image

root = Path(__file__).resolve().parents[1] / 'evidence/v63'
colors = {name: tuple(bytes.fromhex(value)) for name, value in (
    ('Baseline', '96aaf0'), ('Candidate', 'f4b76f'), ('Optimized', '77c5e1'))}
regions = [(255, 425), (440, 695), (710, 970)]
for stage, order in [('initial', ['Optimized', 'Candidate', 'Baseline']),
                     ('reversed', ['Baseline', 'Candidate', 'Optimized']),
                     ('filtered', ['Optimized'])]:
    with Image.open(root / f'colors-{stage}.png') as source:
        image = source.convert('RGB')
    counts = [Counter(image.crop((400, a, 1250, b)).getdata()) for a, b in regions]
    for name, color in colors.items():
        n = [c[color] for c in counts]
        assert all(x > 0 for x in n) if name in order else all(x == 0 for x in n), (stage, name, n)
        print(stage, name, 'bars/donut/line:', n)
    observed = []
    for y in range(270, 430):
        row = Counter(image.crop((450, y, 1200, y+1)).getdata())
        for name, color in colors.items():
            if row[color] > 100 and name not in observed:
                observed.append(name)
    assert observed == order, (stage, observed, order)
print('PASS exact color presence and reordered bar tracks in native captures')
