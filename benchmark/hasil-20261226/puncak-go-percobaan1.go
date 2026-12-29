func puncak(mutasi []int) int {
	saldo, tertinggi := 0, 0
	for _, perubahan := range mutasi {
		saldo += perubahan
		if saldo > tertinggi {
			tertinggi = saldo
		}
	}
	return tertinggi
}
