def main():
    # Di dalam fungsi: s lokal, optimasi in-place CPython berlaku.
    # Di level modul (global) kode yang sama kuadratik (terukur 16 dtk utk 60000).
    s = ""
    for i in range(20000):
        s += "0123456789abcdef"
    print(len(s))
    print(s[0] + s[-1])


main()
