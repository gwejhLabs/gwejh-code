def main():
    xs = []
    for i in range(5000000):
        xs.append(i)
    print(len(xs))
    print(xs[4999999])
    print(sum(xs))


main()
