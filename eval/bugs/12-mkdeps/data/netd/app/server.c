#include "server.h"
#include "session.h"
#include "messages.h"

int server_run(int argc, char **argv)
{
    (void)argc; (void)argv;
    return session_loop();
}
