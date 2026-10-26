//go:build !darwin && !linux

package transactions

func validateRootVolume(string) error { return nil }
