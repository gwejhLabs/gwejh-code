def ringkas_log(kode):
    hasil = []
    sebelumnya = kode[0]
    jumlah = 1

    for x in kode[1:]:
        if x == sebelumnya:
            jumlah += 1
        else:
            hasil.append(f"{sebelumnya}{jumlah}")
            sebelumnya = x
            jumlah = 1

    hasil.append(f"{sebelumnya}{jumlah}")
    return "-".join(hasil)
