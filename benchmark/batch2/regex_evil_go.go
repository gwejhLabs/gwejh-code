package main

import (
	"fmt"
	"regexp"
)

func main() {
	s := ""
	for i := 0; i < 30; i++ {
		s += "a"
	}
	s += "b"
	fmt.Println(regexp.MustCompile(`^(a+)+$`).MatchString(s))
}
