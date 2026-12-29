from typing import List

def alarm_suhu(suhu: List[int], batas: int) -> bool:
    count = 0
    for suhu_tepat in suhu:
        if suhu_tepat > batas:
            count += 1
            if count >= 3:
                return True
        else:
            count = 0
    return False
