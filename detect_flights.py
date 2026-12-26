import socket
import struct
import subprocess
import time
import numpy as np
import pyModeS
from pyModeS.util import crc

REF_LAT, REF_LON = -27.86, 153.31  # Coomera, QLD

rtl_proc = subprocess.Popen(
    ["rtl_tcp", "-a", "127.0.0.1", "-p", "1234"],
    stdout=subprocess.DEVNULL,
    stderr=subprocess.DEVNULL,
)
time.sleep(1.0)

try:
  sock = socket.create_connection(("127.0.0.1", 1234), timeout=5)
  _ = sock.recv(12)
  # 2.0 MSPS (2 samples per µs)
  sock.sendall(struct.pack(">BI", 0x02, 2_000_000))
  sock.sendall(struct.pack(">BI", 0x03, 1))  # Manual gain
  sock.sendall(struct.pack(">BI", 0x04, 496))  # Max gain: 49.6 dB
  sock.sendall(struct.pack(">BI", 0x01, 1_090_000_000))  # 1090 MHz ADS-B

  print("Listening on 1090 MHz in pure Python (Boosted Sensitivity)...")
  planes = {}

  while True:
    raw = sock.recv(262144, socket.MSG_WAITALL)
    iq = (np.frombuffer(raw, dtype=np.uint8).astype(np.float32) - 127.5) / 127.5
    mag = np.hypot(iq[0::2], iq[1::2])

    # Lowered threshold (2.2x noise) + lower preamble ratio (1.5x) to catch weaker distant planes
    noise = np.median(mag)
    candidates = np.where(mag[:-240] > noise * 2.2)[0]

    idx = 0
    while idx < len(candidates):
      i = candidates[idx]
      win = mag[i: i + 16]
      high = (win[0] + win[2] + win[7] + win[9]) / 4.0
      low = np.mean(win[[1, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 15]])

      if high > low * 1.5:
        bits_slice = mag[i + 16: i + 240].reshape(112, 2)
        bits = (bits_slice[:, 0] > bits_slice[:, 1]).astype(int)
        hex_msg = f"{int(''.join(map(str, bits)), 2):028X}"

        if crc(hex_msg) == 0:
          res = pyModeS.decode(hex_msg, reference=(REF_LAT, REF_LON))
          if res.get("df") == 17:
            icao = res["icao"]
            info = planes.setdefault(icao, {})
            for key in (
                "callsign",
                "altitude",
                "latitude",
                "longitude",
                "groundspeed",
                "track",
            ):
              if res.get(key) is not None:
                info[key] = (
                    res[key].strip() if isinstance(res[key], str) else res[key]
                )
            print(f"✈️  [{icao}] {info}")
            while idx < len(candidates) and candidates[idx] < i + 240:
              idx += 1
            continue
      idx += 1
except KeyboardInterrupt:
  print("\nStopped.")
finally:
  sock.close()
  rtl_proc.terminate()
  rtl_proc.wait()
