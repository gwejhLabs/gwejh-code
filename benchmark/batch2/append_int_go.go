package main

import "fmt"

func main() {
	xs := []int{}
	for i := 0; i < 5000000; i++ {
		xs = append(xs, i)
	}
	s := 0
	for _, v := range xs {
		s += v
	}
	fmt.Println(len(xs))
	fmt.Println(xs[4999999])
	fmt.Println(s)
}
