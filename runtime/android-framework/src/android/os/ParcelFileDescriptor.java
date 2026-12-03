// Copyright 2026 Zydra Contributors
// SPDX-License-Identifier: Apache-2.0

package android.os;

import java.io.*;

public class ParcelFileDescriptor implements Closeable {
    public static final int MODE_READ_ONLY = 0x10000000;
    public static final int MODE_WRITE_ONLY = 0x20000000;
    public static final int MODE_READ_WRITE = 0x30000000;

    private final FileDescriptor fd;
    private final Closeable underlying;

    public ParcelFileDescriptor(FileDescriptor fd) {
        this(fd, null);
    }

    private ParcelFileDescriptor(FileDescriptor fd, Closeable underlying) {
        this.fd = fd;
        this.underlying = underlying;
    }

    public static ParcelFileDescriptor open(File file, int mode) throws FileNotFoundException {
        RandomAccessFile raf = new RandomAccessFile(file, (mode & MODE_WRITE_ONLY) != 0 ? "rw" : "r");
        try {
            return new ParcelFileDescriptor(raf.getFD(), raf);
        } catch (IOException e) {
            throw new FileNotFoundException(e.getMessage());
        }
    }

    public FileDescriptor getFileDescriptor() { return fd; }
    public long getStatSize() { return -1; }

    @Override
    public void close() throws IOException {
        if (underlying != null) underlying.close();
    }
}
