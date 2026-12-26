"""Follow NIR hits and compare two neutral changes to the existing Action! test."""
from collect import work, collect
from pathlib import Path


def change(src, clobber):
    old = 'text(index)=Convert(text(index))'
    new = 'text(7-index)=Convert(text(3-index))'
    src = src.replace('\r\n', '\n')
    assert src.count(old) == 1
    src = src.replace(old,new)
    if clobber:
        src = src.replace('BYTE index', 'BYTE index\nBYTE POINTER other')
        src = src.replace('  IF c<32', '  other(index)=c\n  IF c<32')
        src = src.replace('  Transform($7200)', '  other=$7400\n  Transform($7200)')
    return src


def cases():
    fixture = 'fixtures/runtime/late_producer_cleanup.act'
    for mode in ('different', 'write'):
        original = Path(fixture).read_text().replace('\r\n', '\n')
        text = change(original, mode == 'write')
        assert text == change(original.replace('\n','\r\n'),mode == 'write')
        (work / (mode+'.act')).write_text(text)
        assert text.count('BYTE index') == 1
        (work / (mode+'zp.act')).write_text(text.replace('BYTE index', 'BYTE index=$E0'))
    for name,src in [('late',fixture), ('roll','fixtures/runtime/oscar64/rolrortest.act'),
                     ('wide','fixtures/runtime/oscar64/rolrortest_wide.act'),
                     *[(mode, work / (mode+'.act')) for mode in ('different','differentzp','write','writezp')]]:
        for rt in ('cart','standalone'):
            yield dict(case=name+'-'+rt,source=str(src),origin="0x3000")


if __name__ == '__main__':
    for row in cases():
        collect((row,'Os'))
