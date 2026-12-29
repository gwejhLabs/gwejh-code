def awal_inap(biaya: list[int], durasi: int) -> int:
    total = sum(biaya[:durasi])
    terbaik = total
    awal_terbaik = 0

    for i in range(durasi, len(biaya)):
        total += biaya[i] - biaya[i - durasi]
        if total < terbaik:
            terbaik = total
            awal_terbaik = i - durasi + 1

    return awal_terbaik + 1
