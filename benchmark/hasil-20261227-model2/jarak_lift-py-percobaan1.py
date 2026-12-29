def jarak_lift(awal: int, tujuan: list[int]) -> int:
    total_jarak = 0
    current_lantai = awal
    for lantai in tujuan:
        total_jarak += abs(lantai - current_lantai)
        current_lantai = lantai
    return total_jarak
