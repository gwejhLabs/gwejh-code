def jumlah_bus(penumpang: int, kapasitas: int) -> int:
    return (penumpang + kapasitas - 1) // kapasitas if penumpang > 0 else 0
