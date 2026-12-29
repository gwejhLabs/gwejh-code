def nama_juara(peserta, skor):
    indeks_terbaik = 0
    for i in range(1, len(skor)):
        if skor[i] > skor[indeks_terbaik]:
            indeks_terbaik = i
    return peserta[indeks_terbaik]
