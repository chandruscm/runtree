// Use the SDK's socket_fdinfo union (not exposed by Rust libc) rather than
// hard-coding the size or field offsets of Darwin's proc_info structures.
#include <libproc.h>
#include <arpa/inet.h>

int runtree_tcp_listener_port(int pid, int fd) {
    struct socket_fdinfo info;
    if (proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, &info, sizeof(info)) != sizeof(info))
        return -1;
    if (info.psi.soi_kind != SOCKINFO_TCP)
        return 0;
    const struct tcp_sockinfo *tcp = &info.psi.soi_proto.pri_tcp;
    return tcp->tcpsi_state == TSI_S_LISTEN ? ntohs((uint16_t)tcp->tcpsi_ini.insi_lport) : 0;
}
