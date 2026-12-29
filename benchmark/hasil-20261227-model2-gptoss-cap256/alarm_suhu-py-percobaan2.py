def alarm_suhu(suhu: list[int], batas: int) -> bool:
    count = 0
    for t in suhu:
        if t > batas:
            count += 1
