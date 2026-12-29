def kode_antrean(loket: str, nomor: int, prioritas: bool) -> str:
    return f"{loket}-{str(nomor).zfill(3)}" + ("*" if prioritas else "")
