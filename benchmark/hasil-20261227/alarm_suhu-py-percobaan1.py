def alarm_suhu(suhu, batas):
    hitung = 0
    for nilai in suhu:
        if nilai > batas:
            hitung += 1
            if hitung >= 3:
                return True
        else:
            hitung = 0
    return False
