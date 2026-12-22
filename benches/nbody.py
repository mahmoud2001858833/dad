PI = 3.141592653589793
SOLAR_MASS = 4 * PI * PI
DAYS = 365.24

class Body:
    def __init__(self, x, y, z, vx, vy, vz, mass):
        self.x = x
        self.y = y
        self.z = z
        self.vx = vx * DAYS
        self.vy = vy * DAYS
        self.vz = vz * DAYS
        self.mass = mass * SOLAR_MASS

def energy(bodies):
    e = 0.0
    for i, a in enumerate(bodies):
        e += 0.5 * a.mass * (a.vx * a.vx + a.vy * a.vy + a.vz * a.vz)
        for k in range(i + 1, len(bodies)):
            b = bodies[k]
            dx = a.x - b.x
            dy = a.y - b.y
            dz = a.z - b.z
            e -= a.mass * b.mass / (dx * dx + dy * dy + dz * dz) ** 0.5
    return e

def advance(bodies, dt, steps):
    n = len(bodies)
    for _ in range(steps):
        for i in range(n):
            a = bodies[i]
            for k in range(i + 1, n):
                b = bodies[k]
                dx = a.x - b.x
                dy = a.y - b.y
                dz = a.z - b.z
                dist = dx * dx + dy * dy + dz * dz
                mag = dt / (dist * dist ** 0.5)
                a.vx -= dx * b.mass * mag
                a.vy -= dy * b.mass * mag
                a.vz -= dz * b.mass * mag
                b.vx += dx * a.mass * mag
                b.vy += dy * a.mass * mag
                b.vz += dz * a.mass * mag
        for a in bodies:
            a.x += dt * a.vx
            a.y += dt * a.vy
            a.z += dt * a.vz

BODIES = [
    Body(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0),
    Body(4.8414314424647209, -1.16032004402742839, -0.10362204447112311, 0.001660076642744037, 0.007699011184197404, -0.000069046001697206, 0.0009547919384243266),
    Body(8.3433667182445799, 4.124798564124305, -0.403523417114321, -0.00276742510726862, 0.00499852801234917, 0.000023041729757376, 0.000285885980666131),
    Body(12.89436956213913, -15.11115140169863, -0.2233075788926557, 0.0029646013756476, 0.0023784717395948, -0.00002965895685402, 0.0000436624404335156),
    Body(15.37969711485092, -25.9193146099879, 0.179258772950371, 0.0026806777249039, 0.0016282417003824, -0.00009515922545197, 0.000051513890204661),
]
advance(BODIES, 0.01, 20000)
print(energy(BODIES) < 0)
