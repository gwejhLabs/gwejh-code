def alarm_suhu(suhu: list[int], batas: int) -> bool:
    for i in range(len(suhu) - 2):
        if suhu[i] > batas and suhu[i + 1] > batas and suhu[i + 2] > batas:
            return True
    return False
