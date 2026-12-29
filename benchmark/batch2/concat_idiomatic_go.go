package main

import (
	"fmt"
	"strings"
)

func main() {
	var b strings.Builder
	b.Grow(3200000)
	for i := 0; i < 200000; i++ {
		b.WriteString("0123456789abcdef")
	}
	s := b.String()
	fmt.Println(len(s))
	fmt.Println(s[:1] + s[len(s)-1:])
}
