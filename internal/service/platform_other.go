//go:build !darwin

package service

import "os"

func platformUnsupported(path string, info os.FileInfo) string { return "" }
