def kode_antrean(loket: str, nomor: int, prioritas: bool) -> str:
    return f"{loket}-{nomor:03d}{'*' if prioritas else ''}"
