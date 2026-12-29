def jumlah_bus(penumpang: int, kapasitas: int) -> int:
    if penumpang == 0:
        return 0
    return (penumpang + kapasitas - 1) // kapasitas
