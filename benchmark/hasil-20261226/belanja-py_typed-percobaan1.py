def belanja(harga: list[int], jumlah: list[int], diskon: int) -> int:
    return sum(h * j for h, j in zip(harga, jumlah)) - diskon
