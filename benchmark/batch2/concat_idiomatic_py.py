def main():
    s = "".join(["0123456789abcdef"] * 200000)
    print(len(s))
    print(s[0] + s[-1])


main()
