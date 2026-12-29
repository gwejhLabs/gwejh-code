package main

import (
	"fmt"
	"regexp"
)

func main() {
	block := "2026-12-30 01:21:16 INFO user=pengguna action=login ip=192.168.1.10 status=200 ms=12\n" +
		"2026-12-30 01:21:17 WARN user=teman action=upload ip=10.0.0.5 status=404 ms=98\n" +
		"2026-12-30 01:21:18 INFO user=asisten action=download ip=172.16.0.9 status=200 ms=7\n"
	text := block
	for len(text) < 4000000 {
		text = text + text
	}
	pat := regexp.MustCompile(`([0-9]{4}-[0-9]{2}-[0-9]{2}) [0-9:]+ (INFO|WARN)`)
	ms := pat.FindAllStringSubmatch(text, -1)
	total := 0
	for _, m := range ms {
		total += len(m[0])
	}
	fmt.Println(len(text))
	fmt.Println(len(ms))
	fmt.Println(total)
}
