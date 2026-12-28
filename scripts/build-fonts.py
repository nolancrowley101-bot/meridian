# Converts the OFL-licensed Inter and JetBrains Mono web fonts to plain TrueType for Meridian's own rasteriser.
import os
from fontTools.ttLib import TTFont
b = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..')
for p, w, o in [('inter',400,'Sans-Regular'),('inter',500,'Sans-Medium'),('inter',600,'Sans-SemiBold'),
                ('jetbrains-mono',400,'Mono-Regular'),('jetbrains-mono',700,'Mono-Bold')]:
    f = TTFont(f'{b}/build/src/{p}/package/files/{p}-latin-{w}-normal.woff2')
    f.flavor = None
    f.save(f'{b}/assets/fonts/{o}.ttf')
    print(o, 'glyf' in f, 'kern' in f, 'GPOS' in f, f['maxp'].numGlyphs, [hex(c) for c in f.getBestCmap() if c > 0x2000])
