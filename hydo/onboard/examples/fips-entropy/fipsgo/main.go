// fipsgo: Go's FIPS 140-3 mode starts and draws random bytes (Milestone 454). Built with
// GOFIPS140=latest (build.sh), so the mode is on by default; the first random read seeds the
// module's DRBG from the CPU jitter entropy source (crypto/internal/entropy/v1.0.0), whose
// start-up health tests fail when every read of the clock differs by the same amount. After 100
// failed tries the program panics with "fips140/drbg: failed to obtain initial entropy".
package main

import (
	"crypto/fips140"
	"crypto/rand"
	"crypto/sha256"
	"fmt"
	"os"
)

func main() {
	r := make([]byte, 16)
	if _, err := rand.Read(r); err != nil {
		fmt.Println("hydo-fips-go: rand:", err)
		os.Exit(1)
	}
	h := sha256.Sum256([]byte("hydo"))
	fmt.Printf("hydo-fips-go: fips140=%v rand=%x sha256=%x\n", fips140.Enabled(), r, h[:8])
	if !fips140.Enabled() {
		os.Exit(1)
	}
}
