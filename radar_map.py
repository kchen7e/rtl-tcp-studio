from contextlib import asynccontextmanager
from pathlib import Path
import socket
import struct
import subprocess
import threading
import time
from fastapi import FastAPI
from fastapi.responses import FileResponse
import numpy as np
import pyModeS
from pyModeS.util import crc
import uvicorn

REF_LAT, REF_LON = -27.86, 153.31  # Coomera, QLD
WINDOW_SECONDS = 30 * 60  # 30-minute rolling retention window

planes: dict[str, dict] = {}
lock = threading.Lock()

# Precompute 1-bit CRC error lookup table for 112-bit ADS-B messages
_SINGLE_BIT_SYNDROMES: dict[int, int] = {}
for _bit_pos in range(112):
  _test_int = 1 << (111 - _bit_pos)
  _syn = crc(f"{_test_int:028X}")
  _SINGLE_BIT_SYNDROMES[_syn] = _bit_pos


def verify_or_repair_hex(hex_msg: str) -> str | None:
  """Returns valid 28-char hex if CRC passes or can be repaired via 1-bit flip."""
  rem = crc(hex_msg)
  if rem == 0:
    return hex_msg
  bit_pos = _SINGLE_BIT_SYNDROMES.get(rem)
  if bit_pos is not None:
    repaired_int = int(hex_msg, 16) ^ (1 << (111 - bit_pos))
    return f"{repaired_int:028X}"
  return None


def prune_old_planes():
  now = time.time()
  with lock:
    expired = [
        icao
        for icao, p in planes.items()
        if now - p["last_seen"] > WINDOW_SECONDS
    ]
    for icao in expired:
      del planes[icao]


def sdr_worker():
  subprocess.run(["killall", "-9", "rtl_tcp"], stderr=subprocess.DEVNULL)
  rtl_proc = subprocess.Popen(
      ["rtl_tcp", "-a", "127.0.0.1", "-p", "1234"],
      stdout=subprocess.DEVNULL,
      stderr=subprocess.DEVNULL,
  )
  time.sleep(1.0)
  sock = None
  try:
    sock = socket.create_connection(("127.0.0.1", 1234), timeout=5)
    _ = sock.recv(12)
    sock.sendall(struct.pack(">BI", 0x02, 2_000_000))  # 2.0 MSPS
    sock.sendall(struct.pack(">BI", 0x03, 1))  # Manual gain
    sock.sendall(struct.pack(">BI", 0x04, 496))  # Max gain: 49.6 dB
    sock.sendall(struct.pack(">BI", 0x01, 1_090_000_000))  # 1090 MHz ADS-B
    print(
        "📡 High-Sensitivity 1090 MHz Decoder Active -> http://127.0.0.1:8000",
        flush=True,
    )

    while True:
      raw = sock.recv(262144, socket.MSG_WAITALL)
      iq = (
          np.frombuffer(raw, dtype=np.uint8).astype(np.float32) - 127.5
      ) / 127.5
      mag = np.hypot(iq[0::2], iq[1::2])

      noise = np.median(mag)
      candidates = np.where(mag[1:-242] > noise * 1.85)[0] + 1

      idx = 0
      while idx < len(candidates):
        base_i = candidates[idx]
        decoded_hex = None

        # Try exact index and +/- 1 sample phase offsets to catch off-clock weak pulses
        for offset in (0, -1, 1):
          i = base_i + offset
          win = mag[i: i + 16]
          high = (win[0] + win[2] + win[7] + win[9]) / 4.0
          low = np.mean(win[[1, 3, 4, 5, 6, 8, 10, 11, 12, 13, 14, 15]])

          if high > low * 1.35:
            bits_slice = mag[i + 16: i + 240].reshape(112, 2)
            bits = (bits_slice[:, 0] > bits_slice[:, 1]).astype(int)
            raw_hex = f"{int(''.join(map(str, bits)), 2):028X}"
            valid_hex = verify_or_repair_hex(raw_hex)
            if valid_hex is not None:
              decoded_hex = valid_hex
              break

        if decoded_hex is not None:
          res = pyModeS.decode(decoded_hex, reference=(REF_LAT, REF_LON))
          if res.get("df") == 17:
            icao = res["icao"]
            now = time.time()
            with lock:
              p = planes.setdefault(
                  icao,
                  {
                      "icao": icao,
                      "callsign": None,
                      "altitude": None,
                      "latitude": None,
                      "longitude": None,
                      "groundspeed": None,
                      "track": None,
                      "msgs": 0,
                      "first_seen": now,
                      "last_seen": now,
                      "trail": [],
                  },
              )
              p["last_seen"] = now
              p["msgs"] += 1

              if res.get("callsign"):
                p["callsign"] = res["callsign"].strip()
              if res.get("altitude") is not None:
                p["altitude"] = res["altitude"]
              if res.get("groundspeed") is not None:
                p["groundspeed"] = round(res["groundspeed"])
              if res.get("track") is not None:
                p["track"] = round(res["track"], 1)

              lat, lon = res.get("latitude"), res.get("longitude")
              if lat is not None and lon is not None:
                # Sanity check: ignore wild single-bit position glitches (>450 km away)
                if abs(lat - REF_LAT) < 4.5 and abs(lon - REF_LON) < 4.5:
                  p["latitude"] = lat
                  p["longitude"] = lon
                  if (
                      not p["trail"]
                      or abs(p["trail"][-1][0] - lat) > 0.0002
                      or abs(p["trail"][-1][1] - lon) > 0.0002
                  ):
                    p["trail"].append([lat, lon, now])
                  p["trail"] = [
                      pt for pt in p["trail"] if now - pt[2] <= WINDOW_SECONDS
                  ]

            while idx < len(candidates) and candidates[idx] < base_i + 240:
              idx += 1
            continue
        idx += 1
      prune_old_planes()
  finally:
    if sock:
      sock.close()
    rtl_proc.terminate()
    rtl_proc.wait()


@asynccontextmanager
async def lifespan(app: FastAPI):
  threading.Thread(target=sdr_worker, daemon=True).start()
  yield

app = FastAPI(lifespan=lifespan)


@app.get("/api/planes")
def get_planes():
  prune_old_planes()
  now = time.time()
  with lock:
    return {
        "count": len(planes),
        "window_mins": 30,
        "planes": [
            {**p, "age_sec": round(now - p["last_seen"])}
            for p in sorted(
                planes.values(), key=lambda x: x["last_seen"], reverse=True
            )
        ],
    }


@app.get("/")
def index():
  return FileResponse(Path(__file__).with_name("index.html"))


if __name__ == "__main__":
  uvicorn.run(app, host="127.0.0.1", port=8000, log_level="warning")
