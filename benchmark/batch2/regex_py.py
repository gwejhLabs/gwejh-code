import re


def main():
    block = (
        "2026-12-30 01:21:16 INFO user=pengguna action=login ip=192.168.1.10 status=200 ms=12\n"
        "2026-12-30 01:21:17 WARN user=teman action=upload ip=10.0.0.5 status=404 ms=98\n"
        "2026-12-30 01:21:18 INFO user=asisten action=download ip=172.16.0.9 status=200 ms=7\n"
    )
    text = block
    while len(text) < 4000000:
        text = text + text
    pat = re.compile(r"([0-9]{4}-[0-9]{2}-[0-9]{2}) [0-9:]+ (INFO|WARN)")
    count = 0
    total = 0
    for m in pat.finditer(text):
        count += 1
        total += len(m.group(0))
    print(len(text))
    print(count)
    print(total)


main()
