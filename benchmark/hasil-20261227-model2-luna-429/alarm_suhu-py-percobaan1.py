def alarm_suhu(suhu: list[int], batas: int) -> bool:
    berturut = 0
    for nilai in suhu:
        if nilai > batas:
            berturut += 1
            if berturut >= 3:
                return True
        else:
            berturut = 0
    return False
