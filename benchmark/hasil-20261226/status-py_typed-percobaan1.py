def status(stok: int) -> str:
    if stok == 0:
        return "habis"
    if stok <= 4:
        return "menipis"
    return "aman"
