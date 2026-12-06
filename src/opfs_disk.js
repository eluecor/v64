/**
 * OPFS (Origin Private File System) Block-Cached Disk Backend for multi-GB images in browser.
 * Allows mounting 4GB-20GB Windows 7 x64 / Linux disks without loading the entire file into RAM.
 */
export class OPFSDiskBuffer
{
    /**
     * @param {string} filename
     * @param {number} byteLength
     * @param {number} [blockSize=65536]
     * @param {number} [maxCachedBlocks=512] (32 MB default LRU cache)
     */
    constructor(filename, byteLength, blockSize = 65536, maxCachedBlocks = 512)
    {
        this.filename = filename;
        this.byteLength = byteLength;
        this.blockSize = blockSize;
        this.maxCachedBlocks = maxCachedBlocks;
        this.cache = new Map();
        this.syncHandle = null;
    }

    async open()
    {
        const root = await navigator.storage.getDirectory();
        const fileHandle = await root.getFileHandle(this.filename, { create: true });
        if(typeof fileHandle.createSyncAccessHandle === "function")
        {
            this.syncHandle = await fileHandle.createSyncAccessHandle();
            if(this.syncHandle.getSize() < this.byteLength)
            {
                this.syncHandle.truncate(this.byteLength);
            }
        }
        else
        {
            this.fileHandle = fileHandle;
        }
    }

    _getCachedBlock(blockIdx)
    {
        const buf = this.cache.get(blockIdx);
        if(buf !== undefined)
        {
            this.cache.delete(blockIdx);
            this.cache.set(blockIdx, buf);
            return buf;
        }
        return null;
    }

    _putCachedBlock(blockIdx, buf)
    {
        if(this.cache.size >= this.maxCachedBlocks)
        {
            const oldestKey = this.cache.keys().next().value;
            this.cache.delete(oldestKey);
        }
        this.cache.set(blockIdx, buf);
    }

    readSync(offset, length, dest)
    {
        if(!this.syncHandle)
        {
            throw new Error("OPFSDiskBuffer.readSync requires a Web Worker with createSyncAccessHandle");
        }
        let pos = 0;
        while(pos < length)
        {
            const cur = offset + pos;
            const blockIdx = Math.floor(cur / this.blockSize);
            const inBlock = cur % this.blockSize;
            const chunk = Math.min(length - pos, this.blockSize - inBlock);

            let block = this._getCachedBlock(blockIdx);
            if(!block)
            {
                block = new Uint8Array(this.blockSize);
                this.syncHandle.read(block, { at: blockIdx * this.blockSize });
                this._putCachedBlock(blockIdx, block);
            }
            dest.set(block.subarray(inBlock, inBlock + chunk), pos);
            pos += chunk;
        }
    }

    writeSync(offset, src)
    {
        if(!this.syncHandle)
        {
            throw new Error("OPFSDiskBuffer.writeSync requires a Web Worker with createSyncAccessHandle");
        }
        this.syncHandle.write(src, { at: offset });

        let pos = 0;
        while(pos < src.length)
        {
            const cur = offset + pos;
            const blockIdx = Math.floor(cur / this.blockSize);
            const inBlock = cur % this.blockSize;
            const chunk = Math.min(src.length - pos, this.blockSize - inBlock);
            const block = this._getCachedBlock(blockIdx);
            if(block)
            {
                block.set(src.subarray(pos, pos + chunk), inBlock);
            }
            pos += chunk;
        }
    }

    close()
    {
        if(this.syncHandle)
        {
            this.syncHandle.flush();
            this.syncHandle.close();
            this.syncHandle = null;
        }
        this.cache.clear();
    }
}
