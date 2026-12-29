package main

import "fmt"

func main() {
	s := ""
	for i := 0; i < 20000; i++ {
		s += "0123456789abcdef"
	}
	fmt.Println(len(s))
	fmt.Println(s[:1] + s[len(s)-1:])
}
