def nama_juara(peserta: list[str], skor: list[int]) -> str:
    return peserta[max(range(len(skor)), key=lambda i: skor[i])]
