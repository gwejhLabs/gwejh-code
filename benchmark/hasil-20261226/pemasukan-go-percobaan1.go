func pemasukan(mutasi []int) int {
	jumlah := 0
	for _, nilai := range mutasi {
		if nilai > 0 {
			jumlah += nilai
		}
	}
	return jumlah
}
