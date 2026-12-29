def jarak_lift(awal: int, tujuan: list[int]) -> int:
    total = 0
    posisi = awal
    for lantai in tujuan:
        total += abs(lantai - posisi)
        posisi = lantai
    return total
