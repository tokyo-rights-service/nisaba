#pragma once
// All calls run on the main thread. Copy the UTF-8 JSON result before freeing it.
char *nisaba_request(const char *json);
void nisaba_free(char *result);
