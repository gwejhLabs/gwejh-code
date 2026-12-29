def alarm_suhu(suhu: list[int], batas: int) -> bool:
    count = 0
    for t in suhu:
        if t > batas:
            count += 1
            if count >= 3:
                return True
        else:
            count = 0
    return False
