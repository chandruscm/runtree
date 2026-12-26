// Use the SDK's socket_fdinfo union (not exposed by Rust libc) rather than
// hard-coding the size or field offsets of Darwin's proc_info structures.
#include <libproc.h>
#include <arpa/inet.h>
#include <stdint.h>
#include <string.h>

int runtree_tcp_listener_info(int pid, int fd, int *out_family, uint8_t out_addr[16]) {
    if (pid <= 0 || fd < 0)
        return -1;
    struct socket_fdinfo info = {0};
    if (proc_pidfdinfo(pid, fd, PROC_PIDFDSOCKETINFO, &info, sizeof(info)) != sizeof(info))
        return -1;
    if (info.psi.soi_kind != SOCKINFO_TCP)
        return 0;
    const struct tcp_sockinfo *tcp = &info.psi.soi_proto.pri_tcp;
    if (tcp->tcpsi_state != TSI_S_LISTEN)
        return 0;
    if (out_family != NULL && out_addr != NULL) {
        memset(out_addr, 0, 16);
        if (info.psi.soi_family == AF_INET6 || (tcp->tcpsi_ini.insi_vflag & INI_IPV6)) {
            *out_family = 6;
            memcpy(out_addr, &tcp->tcpsi_ini.insi_laddr.ina_6, 16);
        } else if (info.psi.soi_family == AF_INET || (tcp->tcpsi_ini.insi_vflag & INI_IPV4)) {
            *out_family = 4;
            memcpy(out_addr, &tcp->tcpsi_ini.insi_laddr.ina_46.i46a_addr4, 4);
        } else {
            *out_family = 0;
        }
    }
    return ntohs((uint16_t)tcp->tcpsi_ini.insi_lport);
}
