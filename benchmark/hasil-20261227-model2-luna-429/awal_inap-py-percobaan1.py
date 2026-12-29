def awal_inap(biaya: list[int], durasi: int) -> int:
    total = sum(biaya[:durasi])
    termurah = total
    awal = 1

    for i in range(durasi, len(biaya)):
        total += biaya[i] - biaya[i - durasi]
        if total < termurah:
            termurah = total
            awal = i - durasi + 2

    return awal
