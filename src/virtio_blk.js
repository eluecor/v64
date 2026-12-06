import { VirtIO, VIRTIO_F_VERSION_1 } from "./virtio.js";

// For Types Only
import { CPU } from "./cpu.js";

const VIRTIO_BLK_T_IN = 0;
const VIRTIO_BLK_T_OUT = 1;
const VIRTIO_BLK_T_FLUSH = 4;
const VIRTIO_BLK_T_GET_ID = 8;

const VIRTIO_BLK_S_OK = 0;
const VIRTIO_BLK_S_IOERR = 1;
const VIRTIO_BLK_S_UNSUPP = 2;

const VIRTIO_BLK_F_BLK_SIZE = 6;
const VIRTIO_BLK_F_FLUSH = 9;

/**
 * VirtIO Block PCI device (`device_id = 0x1001`, `subsystem_device_id = 2`)
 * built on top of v86's `VirtIO` transport, backed by a flat SyncBuffer/OPFS disk.
 *
 * @constructor
 * @param {CPU} cpu
 * @param {*} disk_buffer
 */
export function VirtIOBlk(cpu, disk_buffer)
{
    this.cpu = cpu;
    this.disk = disk_buffer;
    this.sector_count = disk_buffer ? Math.floor(disk_buffer.byteLength / 512) : 0;

    /** @type {VirtIO} */
    this.virtio = new VirtIO(cpu,
    {
        name: "virtio-blk",
        pci_id: 0x09 << 3,
        device_id: 0x1001,
        subsystem_device_id: 2,
        common:
        {
            initial_port: 0xB800,
            queues:
            [
                {
                    size_supported: 128,
                    notify_offset: 0,
                },
            ],
            features:
            [
                VIRTIO_BLK_F_BLK_SIZE,
                VIRTIO_BLK_F_FLUSH,
                VIRTIO_F_VERSION_1,
            ],
            on_driver_ok: () => {},
        },
        notification:
        {
            initial_port: 0xB900,
            single_handler: false,
            handlers:
            [
                queue_id =>
                {
                    if(queue_id === 0)
                    {
                        this.handle_requests();
                    }
                },
            ],
        },
        isr_status:
        {
            initial_port: 0xBA00,
        },
        device_specific:
        {
            initial_port: 0xBB00,
            struct:
            [
                {
                    bytes: 4,
                    name: "capacity_low",
                    read: () => this.sector_count >>> 0,
                    write: () => {},
                },
                {
                    bytes: 4,
                    name: "capacity_high",
                    read: () => Math.floor(this.sector_count / 0x100000000) >>> 0,
                    write: () => {},
                },
                {
                    bytes: 4,
                    name: "size_max",
                    read: () => 0,
                    write: () => {},
                },
                {
                    bytes: 4,
                    name: "seg_max",
                    read: () => 64,
                    write: () => {},
                },
                {
                    bytes: 4,
                    name: "blk_size",
                    read: () => 512,
                    write: () => {},
                },
            ],
        },
    });
}

VirtIOBlk.prototype.handle_requests = function()
{
    const queue = this.virtio.queues[0];
    while(queue.has_request())
    {
        const request = queue.pop_request();
        this.process_request(request);
    }
    this.virtio.queues[0].flush_replies();
};

VirtIOBlk.prototype.process_request = function(request)
{
    const type_buf = new Uint8Array(16);
    request.read(0, type_buf);
    const dv = new DataView(type_buf.buffer);
    const req_type = dv.getUint32(0, true);
    const sector_lo = dv.getUint32(8, true);
    const sector_hi = dv.getUint32(12, true);
    const sector = sector_lo + sector_hi * 0x100000000;

    let status = VIRTIO_BLK_S_OK;
    const total_in = request.size_in;
    const total_out = request.size_out;

    if(!this.disk)
    {
        status = VIRTIO_BLK_S_IOERR;
    }
    else if(req_type === VIRTIO_BLK_T_IN)
    {
        const data_len = Math.max(0, total_in - 1);
        const offset = sector * 512;
        if(offset + data_len > this.disk.byteLength)
        {
            status = VIRTIO_BLK_S_IOERR;
        }
        else if(data_len > 0)
        {
            const tmp = new Uint8Array(data_len);
            this.disk.get(offset, data_len, slice => tmp.set(slice));
            request.write(0, tmp);
        }
        request.write(data_len, new Uint8Array([status]));
        request.send_reply(data_len + 1);
        return;
    }
    else if(req_type === VIRTIO_BLK_T_OUT)
    {
        const data_len = Math.max(0, total_out - 16);
        const offset = sector * 512;
        if(offset + data_len > this.disk.byteLength)
        {
            status = VIRTIO_BLK_S_IOERR;
        }
        else if(data_len > 0)
        {
            const tmp = new Uint8Array(data_len);
            request.read(16, tmp);
            this.disk.set(offset, tmp, () => {});
        }
        request.write(0, new Uint8Array([status]));
        request.send_reply(1);
        return;
    }
    else if(req_type === VIRTIO_BLK_T_FLUSH)
    {
        status = VIRTIO_BLK_S_OK;
        request.write(0, new Uint8Array([status]));
        request.send_reply(1);
        return;
    }
    else if(req_type === VIRTIO_BLK_T_GET_ID)
    {
        const id_bytes = new Uint8Array(20);
        const label = "v86-virtio-blk";
        for(let i = 0; i < label.length; i++) id_bytes[i] = label.charCodeAt(i);
        const write_len = Math.min(20, Math.max(0, total_in - 1));
        request.write(0, id_bytes.subarray(0, write_len));
        request.write(write_len, new Uint8Array([VIRTIO_BLK_S_OK]));
        request.send_reply(write_len + 1);
        return;
    }
    else
    {
        status = VIRTIO_BLK_S_UNSUPP;
    }

    request.write(0, new Uint8Array([status]));
    request.send_reply(1);
};
