func status(stok int) string {
	if stok == 0 {
		return "habis"
	}
	if stok <= 4 {
		return "menipis"
	}
	return "aman"
}
