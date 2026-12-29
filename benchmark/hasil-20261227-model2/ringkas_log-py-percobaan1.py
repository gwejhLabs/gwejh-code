def ringkas_log(kode: [str]) -> str:
    if not kode:
        return ''
    result = ''
    current = kode[0]
    count = 1
    for i in range(1, len(kode)):
        if kode[i] == current:
            count += 1
        else:
            result += current + (str(count) if count > 1 else '')
            current = kode[i]
            count = 1
    result += current + (str(count) if count > 1 else '')
    return result
