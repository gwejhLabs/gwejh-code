def boleh_masuk(usia: int, punya_tiket: bool, didampingi: bool) -> bool:
    return punya_tiket and (usia >= 12 or didampingi)
