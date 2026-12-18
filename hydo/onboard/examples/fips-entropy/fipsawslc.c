// SPDX-License-Identifier: Apache-2.0
/*
 * fipsawslc: AWS-LC in FIPS mode starts, passes its self-tests and draws random bytes
 * (Milestone 454). Linked statically against AWS-LC-FIPS-3.0.0's libcrypto.a (build.sh). The
 * first RAND_bytes seeds the FIPS DRBG from AWS-LC's CPU jitter entropy source, whose start-up
 * health tests abort the program ("AWS-LC FIPS failure caused by: CPU Jitter entropy RNG
 * initialization failed", status 134) when every read of the clock differs by the same amount.
 */
#include <stdio.h>
#include <openssl/crypto.h>
#include <openssl/rand.h>
#include <openssl/sha.h>

int main(void)
{
	unsigned char r[16], h[SHA256_DIGEST_LENGTH];
	int fips = FIPS_mode(), st = BORINGSSL_self_test(), i;

	if (RAND_bytes(r, sizeof(r)) != 1) {
		printf("hydo-fips-awslc: RAND_bytes failed\n");
		return 1;
	}
	SHA256((const unsigned char *)"hydo", 4, h);
	printf("hydo-fips-awslc: fips_mode=%d self_test=%d rand=", fips, st);
	for (i = 0; i < (int)sizeof(r); i++)
		printf("%02x", r[i]);
	printf(" sha256=");
	for (i = 0; i < 8; i++)
		printf("%02x", h[i]);
	printf("\n");
	return fips == 1 && st == 1 ? 0 : 1;
}
