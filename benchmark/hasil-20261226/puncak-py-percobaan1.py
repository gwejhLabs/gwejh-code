def puncak(mutasi):
    saldo = 0
    tertinggi = 0
    for perubahan in mutasi:
        saldo += perubahan
        tertinggi = max(tertinggi, saldo)
    return tertinggi
