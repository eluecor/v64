#![allow(dead_code)]

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket};

const GW_MAC: [u8; 6] = [0x52, 0x55, 0x0A, 0x00, 0x02, 0x02];
const GW_IP: [u8; 4] = [10, 0, 2, 2];
const DNS_IP: [u8; 4] = [10, 0, 2, 3];
const GUEST_IP: [u8; 4] = [10, 0, 2, 15];

struct UdpSession {
    guest_mac: [u8; 6],
    guest_ip: [u8; 4],
    guest_port: u16,
    remote_ip: [u8; 4],
    remote_port: u16,
    sock: UdpSocket,
}

struct TcpSession {
    guest_mac: [u8; 6],
    guest_ip: [u8; 4],
    guest_port: u16,
    remote_ip: [u8; 4],
    remote_port: u16,
    guest_seq: u32,
    host_seq: u32,
    stream: TcpStream,
    closed: bool,
}

pub struct SlirpNat {
    rx_queue: VecDeque<Vec<u8>>,
    udp_sessions: Vec<UdpSession>,
    tcp_sessions: Vec<TcpSession>,
    ip_id: u16,
}

impl SlirpNat {
    pub fn new() -> Self {
        Self {
            rx_queue: VecDeque::new(),
            udp_sessions: Vec::new(),
            tcp_sessions: Vec::new(),
            ip_id: 1,
        }
    }

    fn checksum16(data: &[u8]) -> u16 {
        let mut sum: u32 = 0;
        let mut i = 0;
        while i + 1 < data.len() {
            sum += u16::from_be_bytes([data[i], data[i + 1]]) as u32;
            i += 2;
        }
        if i < data.len() {
            sum += (data[i] as u32) << 8;
        }
        while (sum >> 16) != 0 {
            sum = (sum & 0xFFFF) + (sum >> 16);
        }
        !(sum as u16)
    }

    fn pseudo_checksum(src: [u8; 4], dst: [u8; 4], proto: u8, l4: &[u8]) -> u16 {
        let mut buf = Vec::with_capacity(12 + l4.len());
        buf.extend_from_slice(&src);
        buf.extend_from_slice(&dst);
        buf.push(0);
        buf.push(proto);
        buf.extend_from_slice(&(l4.len() as u16).to_be_bytes());
        buf.extend_from_slice(l4);
        Self::checksum16(&buf)
    }

    fn build_ipv4_frame(
        &mut self,
        dst_mac: [u8; 6],
        src_ip: [u8; 4],
        dst_ip: [u8; 4],
        proto: u8,
        l4_payload: &[u8],
    ) -> Vec<u8> {
        let total_len = (20 + l4_payload.len()) as u16;
        let mut pkt = Vec::with_capacity(14 + total_len as usize);
        pkt.extend_from_slice(&dst_mac);
        pkt.extend_from_slice(&GW_MAC);
        pkt.extend_from_slice(&0x0800u16.to_be_bytes());

        let ip_start = pkt.len();
        pkt.extend_from_slice(&[0x45, 0x00]);
        pkt.extend_from_slice(&total_len.to_be_bytes());
        self.ip_id = self.ip_id.wrapping_add(1);
        pkt.extend_from_slice(&self.ip_id.to_be_bytes());
        pkt.extend_from_slice(&[0x40, 0x00, 64, proto, 0, 0]);
        pkt.extend_from_slice(&src_ip);
        pkt.extend_from_slice(&dst_ip);
        let csum = Self::checksum16(&pkt[ip_start..ip_start + 20]);
        pkt[ip_start + 10..ip_start + 12].copy_from_slice(&csum.to_be_bytes());
        pkt.extend_from_slice(l4_payload);
        pkt
    }

    fn build_udp_segment(src_ip: [u8; 4], dst_ip: [u8; 4], sport: u16, dport: u16, payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u16;
        let mut udp = Vec::with_capacity(len as usize);
        udp.extend_from_slice(&sport.to_be_bytes());
        udp.extend_from_slice(&dport.to_be_bytes());
        udp.extend_from_slice(&len.to_be_bytes());
        udp.extend_from_slice(&[0, 0]);
        udp.extend_from_slice(payload);
        let csum = Self::pseudo_checksum(src_ip, dst_ip, 17, &udp);
        udp[6..8].copy_from_slice(&csum.to_be_bytes());
        udp
    }

    fn build_tcp_segment(
        src_ip: [u8; 4],
        dst_ip: [u8; 4],
        sport: u16,
        dport: u16,
        seq: u32,
        ack: u32,
        flags: u8,
        payload: &[u8],
    ) -> Vec<u8> {
        let mut tcp = Vec::with_capacity(20 + payload.len());
        tcp.extend_from_slice(&sport.to_be_bytes());
        tcp.extend_from_slice(&dport.to_be_bytes());
        tcp.extend_from_slice(&seq.to_be_bytes());
        tcp.extend_from_slice(&ack.to_be_bytes());
        tcp.push(0x50); // data offset = 5 (20 bytes)
        tcp.push(flags);
        tcp.extend_from_slice(&65535u16.to_be_bytes());
        tcp.extend_from_slice(&[0, 0, 0, 0]); // csum + urg
        tcp.extend_from_slice(payload);
        let csum = Self::pseudo_checksum(src_ip, dst_ip, 6, &tcp);
        tcp[16..18].copy_from_slice(&csum.to_be_bytes());
        tcp
    }

    pub fn tx_frame(&mut self, frame: &[u8]) {
        if frame.len() < 14 {
            return;
        }
        let mut guest_mac = [0u8; 6];
        guest_mac.copy_from_slice(&frame[6..12]);
        let ethertype = u16::from_be_bytes([frame[12], frame[13]]);

        if ethertype == 0x0806 && frame.len() >= 42 {
            // ARP
            let oper = u16::from_be_bytes([frame[20], frame[21]]);
            let tpa = [frame[38], frame[39], frame[40], frame[41]];
            if oper == 1 && (tpa == GW_IP || tpa == DNS_IP) {
                let mut reply = Vec::with_capacity(42);
                reply.extend_from_slice(&guest_mac);
                reply.extend_from_slice(&GW_MAC);
                reply.extend_from_slice(&0x0806u16.to_be_bytes());
                reply.extend_from_slice(&[0, 1, 8, 0, 6, 4, 0, 2]);
                reply.extend_from_slice(&GW_MAC);
                reply.extend_from_slice(&tpa);
                reply.extend_from_slice(&frame[22..32]);
                self.rx_queue.push_back(reply);
            }
            return;
        }

        if ethertype != 0x0800 || frame.len() < 34 {
            return;
        }
        let ip = &frame[14..];
        let ihl = ((ip[0] & 0x0F) as usize) * 4;
        if ihl < 20 || ip.len() < ihl {
            return;
        }
        let proto = ip[9];
        let src_ip = [ip[12], ip[13], ip[14], ip[15]];
        let dst_ip = [ip[16], ip[17], ip[18], ip[19]];
        let l4 = &ip[ihl..];

        match proto {
            1 if l4.len() >= 8 && l4[0] == 8 && dst_ip == GW_IP => {
                // ICMP Echo Request -> Reply
                let mut icmp = l4.to_vec();
                icmp[0] = 0;
                icmp[2] = 0;
                icmp[3] = 0;
                let csum = Self::checksum16(&icmp);
                icmp[2..4].copy_from_slice(&csum.to_be_bytes());
                let pkt = self.build_ipv4_frame(guest_mac, GW_IP, src_ip, 1, &icmp);
                self.rx_queue.push_back(pkt);
            },
            17 if l4.len() >= 8 => {
                let sport = u16::from_be_bytes([l4[0], l4[1]]);
                let dport = u16::from_be_bytes([l4[2], l4[3]]);
                let payload = &l4[8..];
                if dport == 67 && payload.len() >= 240 {
                    // DHCP Discover/Request
                    let mut msg_type = 0u8;
                    let mut i = 240;
                    while i < payload.len() {
                        let opt = payload[i];
                        if opt == 255 { break; }
                        if opt == 0 { i += 1; continue; }
                        if i + 1 >= payload.len() { break; }
                        let olen = payload[i + 1] as usize;
                        if opt == 53 && olen >= 1 && i + 2 < payload.len() {
                            msg_type = payload[i + 2];
                        }
                        i += 2 + olen;
                    }
                    let reply_type = if msg_type == 1 { 2 } else if msg_type == 3 { 5 } else { 0 };
                    if reply_type != 0 {
                        let mut dhcp = vec![0u8; 300];
                        dhcp[0] = 2; // BOOTREPLY
                        dhcp[1] = 1;
                        dhcp[2] = 6;
                        dhcp[4..8].copy_from_slice(&payload[4..8]); // xid
                        dhcp[16..20].copy_from_slice(&GUEST_IP); // yiaddr
                        dhcp[20..24].copy_from_slice(&GW_IP); // siaddr
                        dhcp[28..34].copy_from_slice(&guest_mac);
                        dhcp[236..240].copy_from_slice(&[99, 130, 83, 99]); // magic
                        dhcp[240..272].copy_from_slice(&[
                            53, 1, reply_type,
                            54, 4, GW_IP[0], GW_IP[1], GW_IP[2], GW_IP[3],
                            51, 4, 0, 1, 0x51, 0x80, // 86400s
                            1, 4, 255, 255, 255, 0,
                            3, 4, GW_IP[0], GW_IP[1], GW_IP[2], GW_IP[3],
                            6, 4, DNS_IP[0], DNS_IP[1], DNS_IP[2], DNS_IP[3],
                            255, 0,
                        ]);
                        let udp = Self::build_udp_segment(GW_IP, [255, 255, 255, 255], 67, 68, &dhcp);
                        let pkt = self.build_ipv4_frame(guest_mac, GW_IP, [255, 255, 255, 255], 17, &udp);
                        self.rx_queue.push_back(pkt);
                    }
                    return;
                }

                // Real host UDP NAT
                let pos = self.udp_sessions.iter().position(|s| {
                    s.guest_port == sport && s.remote_ip == dst_ip && s.remote_port == dport
                });
                let idx = if let Some(i) = pos {
                    i
                }
                else if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
                    let _ = sock.set_nonblocking(true);
                    self.udp_sessions.push(UdpSession {
                        guest_mac,
                        guest_ip: src_ip,
                        guest_port: sport,
                        remote_ip: dst_ip,
                        remote_port: dport,
                        sock,
                    });
                    self.udp_sessions.len() - 1
                }
                else {
                    return;
                };
                let target = SocketAddrV4::new(Ipv4Addr::from(dst_ip), dport);
                let _ = self.udp_sessions[idx].sock.send_to(payload, target);
            },
            6 if l4.len() >= 20 => {
                let sport = u16::from_be_bytes([l4[0], l4[1]]);
                let dport = u16::from_be_bytes([l4[2], l4[3]]);
                let seq = u32::from_be_bytes([l4[4], l4[5], l4[6], l4[7]]);
                let doff = ((l4[12] >> 4) as usize) * 4;
                let flags = l4[13];
                let payload = if doff <= l4.len() { &l4[doff..] } else { &[] };

                let pos = self.tcp_sessions.iter().position(|s| {
                    !s.closed && s.guest_port == sport && s.remote_ip == dst_ip && s.remote_port == dport
                });

                if (flags & 0x02) != 0 && pos.is_none() {
                    // SYN -> connect real TcpStream
                    let addr = SocketAddrV4::new(Ipv4Addr::from(dst_ip), dport);
                    if let Ok(stream) = TcpStream::connect_timeout(&addr.into(), std::time::Duration::from_millis(200)) {
                        let _ = stream.set_nonblocking(true);
                        let guest_seq = seq.wrapping_add(1);
                        let host_seq = 0x1000_0001u32;
                        let tcp = Self::build_tcp_segment(
                            dst_ip, src_ip, dport, sport, host_seq, guest_seq, 0x12, &[],
                        );
                        let pkt = self.build_ipv4_frame(guest_mac, dst_ip, src_ip, 6, &tcp);
                        self.rx_queue.push_back(pkt);
                        self.tcp_sessions.push(TcpSession {
                            guest_mac,
                            guest_ip: src_ip,
                            guest_port: sport,
                            remote_ip: dst_ip,
                            remote_port: dport,
                            guest_seq,
                            host_seq: host_seq.wrapping_add(1),
                            stream,
                            closed: false,
                        });
                    }
                    else {
                        let tcp = Self::build_tcp_segment(
                            dst_ip, src_ip, dport, sport, 0, seq.wrapping_add(1), 0x14, &[],
                        );
                        let pkt = self.build_ipv4_frame(guest_mac, dst_ip, src_ip, 6, &tcp);
                        self.rx_queue.push_back(pkt);
                    }
                }
                else if let Some(idx) = pos {
                    let mut ack_tcp: Option<(Vec<u8>, [u8; 6], [u8; 4], [u8; 4])> = None;
                    let mut fin_tcp: Option<(Vec<u8>, [u8; 6], [u8; 4], [u8; 4])> = None;
                    {
                        let s = &mut self.tcp_sessions[idx];
                        if !payload.is_empty() {
                            let _ = s.stream.write_all(payload);
                            s.guest_seq = seq.wrapping_add(payload.len() as u32);
                            let tcp = Self::build_tcp_segment(
                                s.remote_ip, s.guest_ip, s.remote_port, s.guest_port,
                                s.host_seq, s.guest_seq, 0x10, &[],
                            );
                            ack_tcp = Some((tcp, s.guest_mac, s.remote_ip, s.guest_ip));
                        }
                        if (flags & 0x05) != 0 {
                            s.closed = true;
                            let tcp = Self::build_tcp_segment(
                                s.remote_ip, s.guest_ip, s.remote_port, s.guest_port,
                                s.host_seq, seq.wrapping_add(1), 0x11, &[],
                            );
                            fin_tcp = Some((tcp, s.guest_mac, s.remote_ip, s.guest_ip));
                        }
                    }
                    if let Some((tcp, mac, rip, gip)) = ack_tcp {
                        let pkt = self.build_ipv4_frame(mac, rip, gip, 6, &tcp);
                        self.rx_queue.push_back(pkt);
                    }
                    if let Some((tcp, mac, rip, gip)) = fin_tcp {
                        let pkt = self.build_ipv4_frame(mac, rip, gip, 6, &tcp);
                        self.rx_queue.push_back(pkt);
                    }
                }
            },
            _ => {},
        }
    }

    pub fn poll_rx(&mut self) -> Vec<Vec<u8>> {
        let mut buf = [0u8; 1500];
        let mut extra_pkts = Vec::new();

        for s in &self.udp_sessions {
            while let Ok((n, _)) = s.sock.recv_from(&mut buf) {
                let udp = Self::build_udp_segment(
                    s.remote_ip, s.guest_ip, s.remote_port, s.guest_port, &buf[..n],
                );
                extra_pkts.push((s.guest_mac, s.remote_ip, s.guest_ip, 17u8, udp));
            }
        }

        for s in &mut self.tcp_sessions {
            if s.closed {
                continue;
            }
            match s.stream.read(&mut buf) {
                Ok(0) => {
                    s.closed = true;
                    let tcp = Self::build_tcp_segment(
                        s.remote_ip, s.guest_ip, s.remote_port, s.guest_port,
                        s.host_seq, s.guest_seq, 0x11, &[],
                    );
                    s.host_seq = s.host_seq.wrapping_add(1);
                    extra_pkts.push((s.guest_mac, s.remote_ip, s.guest_ip, 6u8, tcp));
                },
                Ok(n) => {
                    let tcp = Self::build_tcp_segment(
                        s.remote_ip, s.guest_ip, s.remote_port, s.guest_port,
                        s.host_seq, s.guest_seq, 0x18, &buf[..n],
                    );
                    s.host_seq = s.host_seq.wrapping_add(n as u32);
                    extra_pkts.push((s.guest_mac, s.remote_ip, s.guest_ip, 6u8, tcp));
                },
                Err(_) => {},
            }
        }
        self.tcp_sessions.retain(|s| !s.closed);

        for (mac, sip, dip, proto, l4) in extra_pkts {
            let pkt = self.build_ipv4_frame(mac, sip, dip, proto, &l4);
            self.rx_queue.push_back(pkt);
        }

        let mut out = Vec::new();
        while let Some(p) = self.rx_queue.pop_front() {
            out.push(p);
        }
        out
    }
}
