// Anora's Rust code (crates/mobile).
char *anora_call(const char *request);
void anora_free(char *answer);
/// Fills five floats from 0 to 1: how strongly each band sounds now, low to high.
void anora_levels(float *out);
#import "Discord.h"
