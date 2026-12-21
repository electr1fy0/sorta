package main

import (
	"os"

	"github.com/electr1fy0/sorta/cmd"
	"github.com/joho/godotenv"
)

func main() {
	if !cmd.IsMachineInvocation(os.Args[1:]) {
		godotenv.Load()
	}

	cmd.Execute()
}
