// Rollout reference oracle for the TachiAI port. Drives the rollout job of
// the installed BGBlitz 3.4.x (bgblitz.play.f: settings m, factory t, job
// r/s, candidate g, statistics q, dice d) by reflection and prints JSON
// lines. Every double is printed with Double.toString.
//
// Engine as in the other oracles: plain forward pass, asymmetric Janowski
// cube model (what the GUI sets at start-up), Bebop tie-break on, and the
// cache of every candidate's evaluator off (the cache is static and on by
// default, so results would depend on what ran before).
//
// Commands (stdin, one per line):
//   dice <trials> <seed> <count> <rolls>
//       The rollout dice (play.f.d) of a job with <trials> trials: for
//       trial t < count, reseeded with seed + 3t, its first <rolls> rolls
//       as [red, green] pairs.
//   rollout <trials> <ply> <seed> <truncated 0|1> <horizon> <vr 0|1> <cube 0|1> <ignoreScore 0|1> <XGID>
//       t.a(Position, m) and run(). An XGID with dice is a checker-play
//       rollout (BGBlitz picks the candidates), one without ("00") a
//       position rollout, which is a cube-decision rollout when <cube> is 1
//       and the side on roll has cube access. Each candidate reports its
//       position (after the play, for a checker candidate) and its
//       statistics: count, mean Equity (q.c()), variance (q.d()) and the
//       raw sums.
// Absolute boards: index p = White's point p (White positive), 0 = Black's
// bar, 25 = White's bar, as neondojo-tachiai's Board::from_absolute.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.io.PrintStream;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.List;

public final class RolloutOracle {
    static Class<?> BOARD, EQ, POS, XGID, M, T, R, G, Q, D, AQ, ROLL;
    static Field[] eqFields;
    static final String[] EQ_NAMES = {"equity", "myWins", "myGammon", "myBackGammon", "oppWins", "oppGammon", "oppBackGammon", "stdDeviation", "matchEquity", "useMatchEquity"};
    static final String[] STATS = {"a", "b", "c", "d", "e", "f"};
    static final String[] STAT_NAMES = {"cubeless", "cubeless2", "cubeful", "noDouble", "doubleTake", "doublePass"};
    static final PrintStream OUT = System.out;

    static Field f(Class<?> c, String n) throws Exception {
        Field x = c.getDeclaredField(n);
        x.setAccessible(true);
        return x;
    }

    public static void main(String[] args) throws Exception {
        Class.forName("fbut.neuralnet.g").getField("a").setBoolean(null, true);
        Class<?> E = Class.forName("bgblitz.cube.e");
        Class.forName("bgblitz.cube.b").getMethod("a", E).invoke(null, E.getField("b").get(null));
        Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, true);
        BOARD = Class.forName("bgblitz.Board");
        EQ = Class.forName("bgblitz.bot.Equity");
        POS = Class.forName("bgblitz.Position");
        XGID = Class.forName("bgblitz.XGID");
        M = Class.forName("bgblitz.play.f.m");
        T = Class.forName("bgblitz.play.f.t");
        R = Class.forName("bgblitz.play.f.r");
        G = Class.forName("bgblitz.play.f.g");
        Q = Class.forName("bgblitz.play.f.q");
        D = Class.forName("bgblitz.play.f.d");
        AQ = Class.forName("bgblitz.aQ");
        ROLL = Class.forName("bgblitz.Roll");
        eqFields = new Field[EQ_NAMES.length];
        for (int k = 0; k < EQ_NAMES.length; k++) eqFields[k] = f(EQ, EQ_NAMES[k]);
        // The job prints to System.out (variance reduction, three lines per
        // half-move): keep it out of the JSON.
        System.setOut(new PrintStream(OutputStream.nullOutputStream()));

        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] a = line.split("\\s+");
            try {
                switch (a[0]) {
                    case "dice" -> OUT.println(dice(a));
                    case "rollout" -> OUT.println(rollout(a));
                    default -> OUT.println("{\"error\":\"unknown command\"}");
                }
            } catch (Throwable t) {
                Throwable c = t;
                while (c.getCause() != null) c = c.getCause();
                OUT.println("{\"error\":" + q(c.toString()) + ",\"line\":" + q(line) + "}");
            }
            OUT.flush();
        }
        System.exit(0);
    }

    static String dice(String[] a) throws Exception {
        int trials = Integer.parseInt(a[1]), seed = Integer.parseInt(a[2]);
        int count = Integer.parseInt(a[3]), rolls = Integer.parseInt(a[4]);
        Object dice = D.getConstructor(int.class, boolean.class).newInstance(seed, true);
        D.getMethod("b", int.class).invoke(dice, trials);
        Method setSeed = AQ.getMethod("a", int.class), roll = AQ.getMethod("a", ROLL), reset = D.getMethod("a");
        Field red = ROLL.getField("red"), green = ROLL.getField("green");
        StringBuilder sb = new StringBuilder("{\"cmd\":\"dice\",\"trials\":").append(trials).append(",\"seed\":").append(seed).append(",\"rolls\":[");
        for (int t = 0; t < count; t++) {
            setSeed.invoke(dice, seed + 3 * t);
            sb.append(t > 0 ? ",[" : "[");
            for (int k = 0; k < rolls; k++) {
                Object r = ROLL.getConstructor().newInstance();
                roll.invoke(dice, r);
                sb.append(k > 0 ? "," : "").append('[').append(red.getInt(r)).append(',').append(green.getInt(r)).append(']');
            }
            sb.append(']');
            reset.invoke(dice);
        }
        return sb.append("]}").toString();
    }

    static String rollout(String[] a) throws Exception {
        int trials = Integer.parseInt(a[1]), ply = Integer.parseInt(a[2]), seed = Integer.parseInt(a[3]);
        boolean truncated = a[4].equals("1");
        int horizon = Integer.parseInt(a[5]);
        boolean vr = a[6].equals("1"), cube = a[7].equals("1"), ignoreScore = a[8].equals("1");
        String xgid = a[9];
        Object pos = POS.getConstructor(XGID).newInstance(XGID.getConstructor(String.class).newInstance(xgid));
        StringBuilder sb = new StringBuilder("{\"cmd\":\"rollout\",\"xgid\":").append(q(xgid))
            .append(",\"trials\":").append(trials).append(",\"ply\":").append(ply).append(",\"seed\":").append(seed)
            .append(",\"truncated\":").append(truncated).append(",\"horizon\":").append(horizon)
            .append(",\"vr\":").append(vr).append(",\"cubeful\":").append(cube).append(",\"ignoreScore\":").append(ignoreScore)
            .append(",\"position\":").append(posJson(pos));
        Object cfg = M.getConstructor().newInstance();
        // Both off first: the setters refuse variance reduction with the cube.
        M.getMethod("b", boolean.class).invoke(cfg, false);
        M.getMethod("c", boolean.class).invoke(cfg, false);
        M.getMethod("b", int.class).invoke(cfg, trials);
        M.getMethod("c", int.class).invoke(cfg, ply);
        M.getMethod("d", int.class).invoke(cfg, seed);
        M.getMethod("a", boolean.class).invoke(cfg, truncated);
        M.getMethod("a", int.class).invoke(cfg, horizon);
        M.getMethod("b", boolean.class).invoke(cfg, vr);
        M.getMethod("c", boolean.class).invoke(cfg, cube);
        M.getMethod("d", boolean.class).invoke(cfg, ignoreScore);
        Object job = T.getMethod("a", POS, M).invoke(null, pos, cfg);
        List<?> candidates = (List<?>) f(R, "d").get(job);
        for (Object g : candidates) {
            Object ev = f(G, "m").get(g);
            ev.getClass().getMethod("setUseCache", boolean.class).invoke(ev, false);
        }
        sb.append(",\"cubeDecision\":").append(f(R, "i").get(job));
        long t0 = System.nanoTime();
        R.getMethod("run").invoke(job);
        sb.append(",\"ns\":").append(System.nanoTime() - t0).append(",\"candidates\":[");
        for (int i = 0; i < candidates.size(); i++) {
            Object g = candidates.get(i);
            sb.append(i > 0 ? "," : "").append("{\"move\":").append(q(String.valueOf(f(G, "o").get(g))))
                .append(",\"invert\":").append(f(G, "j").get(g))
                .append(",\"done\":").append(f(G, "l").get(g))
                .append(",\"position\":").append(posJson(f(G, "p").get(g)));
            for (int k = 0; k < STATS.length; k++) {
                Object stat = f(G, STATS[k]).get(g);
                if (stat == null) continue;
                sb.append(",\"").append(STAT_NAMES[k]).append("\":{\"count\":").append(Q.getMethod("b").invoke(stat))
                    .append(",\"mean\":").append(eqJson(Q.getMethod("c").invoke(stat)))
                    .append(",\"variance\":").append(num(Q.getMethod("d").invoke(stat)))
                    .append(",\"sum\":").append(num(f(Q, "k").get(stat)))
                    .append(",\"sumSquares\":").append(num(f(Q, "l").get(stat)))
                    .append(",\"counts\":").append(java.util.Arrays.toString((int[]) f(Q, "d").get(stat)))
                    .append('}');
            }
            sb.append('}');
        }
        return sb.append("]}").toString();
    }

    static String posJson(Object pos) throws Exception {
        Object board = POS.getField("board").get(pos);
        return new StringBuilder("{\"x\":").append(POS.getField("whosOn").getShort(pos))
            .append(",\"diceRed\":").append(POS.getField("diceRed").getShort(pos))
            .append(",\"diceGreen\":").append(POS.getField("diceGreen").getShort(pos))
            .append(",\"matchLength\":").append(POS.getField("matchLength").getShort(pos))
            .append(",\"scoreGreen\":").append(POS.getField("scoreGreen").getShort(pos))
            .append(",\"scoreRed\":").append(POS.getField("scoreRed").getShort(pos))
            .append(",\"crawford\":").append(POS.getMethod("isCrawford").invoke(pos))
            .append(",\"jacoby\":").append(POS.getMethod("useJacoby").invoke(pos))
            .append(",\"cube\":").append(BOARD.getMethod("getCube").invoke(board))
            .append(",\"cubeOwner\":").append(BOARD.getMethod("getCubeOwner").invoke(board))
            .append(",\"board\":").append(abs(board)).append('}').toString();
    }

    static String abs(Object board) throws Exception {
        byte[] c = (byte[]) f(BOARD, "c").get(board);
        StringBuilder sb = new StringBuilder("[").append(c[24]);
        for (int p = 1; p <= 24; p++) sb.append(',').append(c[24 - p]);
        return sb.append(',').append(c[25]).append(']').toString();
    }

    static String eqJson(Object eq) throws Exception {
        StringBuilder sb = new StringBuilder("{");
        for (int k = 0; k < eqFields.length; k++) {
            if (k > 0) sb.append(',');
            sb.append('"').append(EQ_NAMES[k]).append("\":").append(num(eqFields[k].get(eq)));
        }
        return sb.append('}').toString();
    }

    // JSON has no NaN/Infinity: those are written as strings.
    static String num(Object v) {
        if (v instanceof Double d && (d.isNaN() || d.isInfinite())) return q(d.toString());
        return String.valueOf(v);
    }

    static String q(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }
}
