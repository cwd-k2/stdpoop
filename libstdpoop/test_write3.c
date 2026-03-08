/* Test helper: writes a message to fd 3. */
#include <unistd.h>
#include <string.h>

int main(void)
{
    const char *msg = "hello from fd 3\n";
    write(3, msg, strlen(msg));
    return 0;
}
