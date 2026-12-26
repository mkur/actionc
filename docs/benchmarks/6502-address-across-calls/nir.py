"""Find results of direct calls stored through the same captured base as an argument load."""
import csv
from pathlib import Path
import re
from collect import work


def parts(place):
    indexed = re.fullmatch(r'(.+?)\[(.*);(\d+)\]', place)
    if indexed:
        return indexed.groups()
    if place.startswith('*'):
        return place[1:], "0", "deref"


def scan(text):
    rows = []
    for body in re.split(r'^routine r\d+ ', text.replace('\r\n', '\n'), flags=re.M)[1:]:
        caller = body.split()[0]
        for chunk in re.split(r'^bb(\d+).*?:$', body, flags=re.M)[2::2]:
            loaded, calls = {}, {}
            for line in chunk.splitlines():
                line = line.strip()
                load = re.fullmatch(r'(%t\d+):(\w+) = load (.+)', line)
                if load and (read := parts(load[3])):
                    loaded[load[1]] = read
                call = re.match(r'(%t\d+):(\w+) = call ([^ (]+)\((.*?)\) ', line)
                if call:
                    calls[call[1]] = (call[2],call[3],[loaded[v] for v in re.findall(r'%t\d+',call[4]) if v in loaded])
                store = re.fullmatch(r'store (.+) = (%t\d+)', line)
                if store and store[2] in calls and (write := parts(store[1])):
                    ty, name, args = calls[store[2]]
                    for read in args:
                        rows.append([caller,name,ty,*read,*write,read[0]==write[0]])
    return rows


if __name__ == '__main__':
    folder = work / 'screen'
    paths = sorted(folder.rglob('*.nir'))
    with (work / 'nir.csv').open('w', newline='') as stream:
        writer = csv.writer(stream, lineterminator='\n')
        writer.writerow('source caller callee result read_base read_index read_stride store_base store_index store_stride same'.split())
        for path in paths:
            src = path.read_bytes().decode().replace('\r\n','\n')
            rows = scan(src)
            assert rows == scan(src.replace('\n','\r\n'))
            writer.writerows([[path.relative_to(folder).with_suffix(''), *r] for r in rows])
    print(len(paths), 'optimized programs')
