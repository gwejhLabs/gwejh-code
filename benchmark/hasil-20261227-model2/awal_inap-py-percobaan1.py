def awal_inap(biaya: list[int], durasi: int) -> int:
    min_biaya = float('inf')
    awal_malam = 0
    for i in range(len(biaya) - durasi + 1):
        total_biaya = sum(biaya[i:i+durasi])
        if total_biaya < min_biaya:
            min_biaya = total_biaya
            awal_malam = i + 1
    return awal_malam
