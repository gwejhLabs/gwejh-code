import re


def main():
    s = "a" * 30 + "b"
    print(str(bool(re.match(r"^(a+)+$", s))).lower())


main()
