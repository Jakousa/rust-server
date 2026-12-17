# Unity SDK Starter Guide (`mmo-client-ffi`)

> **Status:** Starter C-ABI binding guide (Epic #274 Foundation).
> **CEO Escalation Gate 2:** Full first-priority Unity UPM package and C# wrapper investment is gated on **CEO Escalation Gate 2** (engine SDK prioritization after C-ABI foundation validation).

## Overview
Unity projects can bind `mmo-client-ffi` (`crates/client-ffi/`) via C# `DllImport` P/Invoke to decode `0x4D4D` server packets and encode `ClientPacket::Movement` frames with zero wire-codec duplication.

## Build the Native Plugin
```bash
cargo build --release --package mmo-client-ffi
```
Copy the compiled shared library (`mmo_client_ffi.dll`, `libmmo_client_ffi.so`, or `libmmo_client_ffi.dylib`) into `Assets/Plugins/<Platform>/`.

## C# P/Invoke Starter Declarations
Refer to [`crates/client-ffi/include/mmo_client.h`](../../crates/client-ffi/include/mmo_client.h) for authoritative types and signatures:

```csharp
using System;
using System.Runtime.InteropServices;

[StructLayout(LayoutKind.Sequential)]
public struct MmoVec3 {
    public float x, y, z;
}

public enum MmoClientStatus : int {
    Ok = 0,
    ErrNullPointer = 1,
    ErrInvalidPacket = 2,
    ErrBufferTooSmall = 3,
    ErrEntityNotFound = 4,
}

public static class MmoClientNative {
    private const string Lib = "mmo_client_ffi";

    [DllImport(Lib)] public static extern IntPtr mmo_client_new();
    [DllImport(Lib)] public static extern void mmo_client_free(IntPtr client);
    [DllImport(Lib)] public static extern MmoClientStatus mmo_client_process_packet(IntPtr client, byte[] data, UIntPtr len);
    [DllImport(Lib)] public static extern MmoClientStatus mmo_client_encode_movement(
        ulong entityId, float x, float y, float z, float yaw, uint sequence,
        byte[] outBuf, UIntPtr outCap, out UIntPtr outLen);
    [DllImport(Lib)] public static extern UIntPtr mmo_client_entity_count(IntPtr client);
    [DllImport(Lib)] public static extern MmoClientStatus mmo_client_get_entity_position(IntPtr client, ulong entityId, out MmoVec3 outPos);
}
```
