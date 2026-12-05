// Match-play reference oracle for the TachiAI port (match equity tables,
// MatchEquityCalculator, EMG, match-play 1-ply/n-ply evaluate and chooseMove).
// Drives the installed BGBlitz 3.4.x engine (bgblitz.bot.tachiai.p.f(),
// TachiAI6_nf) by reflection and prints JSON lines. Every double is printed
// with Double.toString (shortest round-trip representation).
//
// Commands (stdin, one per line):
//   pos <XGID>                       Position fields, MatchEquityCalculator fields, EMG for both sides.
//   met <TYPE|default|cubeless> <n>  b(x,y) and a(x,y) (post-Crawford) of a MET for x,y = 1..n.
//   metset <TYPE> <rate%>            bgblitz.cube.w.a(String,Integer): switch the default MET.
//   mwc <XGID> <y> <w> <g> <b> <l> <lg> <lb>
//                                    MEC.a / MEC.b on a synthetic Equity seen by y.
//   eval <ply> same|flip <XGID>      o.evaluate(board, x, y, eq, ply, new c(position)).
//   choose <ply> <n> same|flip <d1> <d2> <XGID>
//   choose1 <n> same|flip <d1> <d2> <XGID>
//   filter <n>, cache on|off, bebop on|off, tiebreak on|off.
// Absolute boards: index p = White's point p (White positive), 0 = Black's
// bar, 25 = White's bar, as neondojo-tachiai's Board::from_absolute.

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

public final class MatchOracle {
    static Object engine;
    static Class<?> O, BOARD, EQ, CTX, POS, XGID, MOVE, MEP, MEC, EMG, V, W, Z;
    static Method evaluate, chooseMove, chooseMove1ply, applyMove, boardClone, mecA, mecB, mecEmg, emgA, vB, vA, vSize;
    static Field boardC, mepMove, mepEq, ctxMec;
    static Field[] eqFields, mecFields;
    static Field emgB, emgC;
    static final String[] EQ_NAMES = {"equity", "myWins", "myGammon", "myBackGammon", "oppWins", "oppGammon", "oppBackGammon", "stdDeviation", "matchEquity", "useMatchEquity"};
    static final String[] MEC_NAMES = {"b", "c", "d", "e", "i"};

    public static void main(String[] args) throws Exception {
        Class.forName("fbut.neuralnet.g").getField("a").setBoolean(null, true);
        O = Class.forName("bgblitz.bot.tachiai.o");
        BOARD = Class.forName("bgblitz.Board");
        EQ = Class.forName("bgblitz.bot.Equity");
        CTX = Class.forName("bgblitz.bot.tachiai.c");
        POS = Class.forName("bgblitz.Position");
        XGID = Class.forName("bgblitz.XGID");
        MOVE = Class.forName("bgblitz.Move");
        MEP = Class.forName("bgblitz.play.MoveEquityPair");
        MEC = Class.forName("bgblitz.bot.tachiai.MatchEquityCalculator");
        EMG = Class.forName("bgblitz.cube.EMG");
        V = Class.forName("bgblitz.cube.v");
        W = Class.forName("bgblitz.cube.w");
        Z = Class.forName("bgblitz.cube.z");
        engine = Class.forName("bgblitz.bot.tachiai.p").getMethod("f").invoke(null);
        O.getMethod("setUseCache", boolean.class).invoke(engine, false);
        O.getMethod("setNoise", double.class).invoke(engine, 0.0);
        O.getMethod("setUseBebop", boolean.class).invoke(engine, true);
        Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, true);
        evaluate = O.getMethod("evaluate", BOARD, int.class, int.class, EQ, int.class, CTX);
        chooseMove = O.getMethod("chooseMove", BOARD, int.class, int.class, int.class, int.class, EQ, int.class, int.class, CTX);
        chooseMove1ply = engine.getClass().getMethod("chooseMove1ply", BOARD, int.class, int.class, int.class, int.class, EQ, int.class, CTX);
        applyMove = BOARD.getMethod("a", MOVE);
        boardClone = BOARD.getMethod("clone");
        boardC = BOARD.getDeclaredField("c");
        boardC.setAccessible(true);
        mepMove = MEP.getField("move");
        mepEq = MEP.getField("eq");
        ctxMec = CTX.getField("a");
        mecA = MEC.getMethod("a", EQ, int.class);
        mecB = MEC.getMethod("b", EQ, int.class);
        mecEmg = MEC.getMethod("a", int.class);
        emgA = EMG.getMethod("a", double.class);
        emgB = EMG.getDeclaredField("b");
        emgB.setAccessible(true);
        emgC = EMG.getDeclaredField("c");
        emgC.setAccessible(true);
        vB = V.getMethod("b", int.class, int.class);
        vA = V.getMethod("a", int.class, int.class);
        vSize = V.getMethod("b");
        eqFields = new Field[EQ_NAMES.length];
        for (int k = 0; k < EQ_NAMES.length; k++) {
            eqFields[k] = EQ.getDeclaredField(EQ_NAMES[k]);
            eqFields[k].setAccessible(true);
        }
        mecFields = new Field[MEC_NAMES.length];
        for (int k = 0; k < MEC_NAMES.length; k++) {
            mecFields[k] = MEC.getDeclaredField(MEC_NAMES[k]);
            mecFields[k].setAccessible(true);
        }
        System.err.println("engine " + engine.getClass().getName());

        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] a = line.split("\\s+");
            try {
                switch (a[0]) {
                    case "pos" -> System.out.println(pos(a[1]));
                    case "met" -> System.out.println(met(a[1], Integer.parseInt(a[2])));
                    case "metraw" -> System.out.println(metraw(a[1]));
                    case "metuse" -> metUse = a[1].equals("default") ? null : a[1];
                    case "metset" -> W.getMethod("a", String.class, Integer.class).invoke(null, a[1], Integer.valueOf(a[2]));
                    case "mwc" -> System.out.println(mwc(a));
                    case "eval" -> System.out.println(eval(Integer.parseInt(a[1]), a[2].equals("flip"), a[3]));
                    case "choose" -> System.out.println(choose(Integer.parseInt(a[1]), Integer.parseInt(a[2]), a[3].equals("flip"), Integer.parseInt(a[4]), Integer.parseInt(a[5]), a[6], false));
                    case "choose1" -> System.out.println(choose(1, Integer.parseInt(a[1]), a[2].equals("flip"), Integer.parseInt(a[3]), Integer.parseInt(a[4]), a[5], true));
                    case "filter" -> O.getMethod("setMultiSearchFilter", int.class).invoke(engine, Integer.parseInt(a[1]));
                    case "cache" -> O.getMethod("setUseCache", boolean.class).invoke(engine, a[1].equals("on"));
                    case "bebop" -> O.getMethod("setUseBebop", boolean.class).invoke(engine, a[1].equals("on"));
                    case "tiebreak" -> Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, a[1].equals("on"));
                    default -> System.out.println("{\"error\":\"unknown command\"}");
                }
            } catch (Throwable t) {
                Throwable c = t;
                while (c.getCause() != null) c = c.getCause();
                System.out.println("{\"error\":" + q(c.toString()) + ",\"line\":" + q(line) + "}");
            }
            System.out.flush();
        }
        System.exit(0);
    }

    // metuse <TYPE>: replace the context's MEC by new MEC(met(TYPE), b, d, e, c, i)
    // with the same score (as TachiAIPosEvaluator builds it), to run the search
    // with another table. "metuse default" goes back to MEC(Position).
    static String metUse = null;

    static Object[] position(String xgid) throws Exception {
        Object pos = POS.getConstructor(XGID).newInstance(XGID.getConstructor(String.class).newInstance(xgid));
        Object board = POS.getField("board").get(pos);
        int who = POS.getField("whosOn").getShort(pos);
        Object ctx = CTX.getConstructor(POS).newInstance(pos);
        Object mec = ctxMec.get(ctx);
        if (metUse != null && mec != null) {
            Object[] f = new Object[mecFields.length];
            for (int k = 0; k < f.length; k++) f[k] = mecFields[k].get(mec);
            // MEC_NAMES = b, c, d, e, i
            Object v = met(metUse);
            V.getMethod("a", int.class).invoke(v, (int) POS.getField("matchLength").getShort(pos));
            ctxMec.set(ctx, MEC.getConstructor(V, boolean.class, int.class, int.class, int.class, int.class)
                .newInstance(v, f[0], f[2], f[3], f[1], f[4]));
        }
        return new Object[] {pos, board, who, ctx};
    }

    static Object met(String type) throws Exception {
        if (type.equals("default")) return W.getMethod("b").invoke(null);
        if (type.equals("cubeless")) return W.getMethod("c").invoke(null);
        Object box = W.getMethod("a").invoke(null);
        Object z = Z.getMethod("valueOf", String.class).invoke(null, type);
        return W.getMethod("b", Z, double.class).invoke(box, z, 0.26);
    }

    static String met(String type, int n) throws Exception {
        Object v = met(type);
        StringBuilder sb = new StringBuilder("{\"cmd\":\"met\",\"type\":").append(q(type)).append(",\"class\":").append(q(v.getClass().getName()))
            .append(",\"desc\":").append(q(String.valueOf(v))).append(",\"size\":").append(vSize.invoke(v)).append(",\"me\":[");
        for (int x = 1; x <= n; x++) {
            if (x > 1) sb.append(',');
            sb.append('[');
            for (int y = 1; y <= n; y++) {
                if (y > 1) sb.append(',');
                sb.append(vB.invoke(v, x, y));
            }
            sb.append(']');
        }
        // Post-Crawford: a(x, 1) (x-away against a 1-away leader) and a(1, y).
        sb.append("],\"pc_x1\":[");
        for (int x = 1; x <= n; x++) {
            if (x > 1) sb.append(',');
            sb.append(vA.invoke(v, x, 1));
        }
        sb.append("],\"pc_1y\":[");
        for (int y = 1; y <= n; y++) {
            if (y > 1) sb.append(',');
            sb.append(vA.invoke(v, 1, y));
        }
        // v.a(x, y, cube) -> bgblitz.cube.m (a, b), a cube-decision helper.
        sb.append("],\"cube_points\":[");
        Method cp = V.getMethod("a", int.class, int.class, int.class);
        Class<?> M = Class.forName("bgblitz.cube.m");
        boolean first = true;
        for (int x = 1; x <= Math.min(n, 13); x++)
            for (int y = 1; y <= Math.min(n, 13); y++)
                for (int c = 1; c <= 4; c *= 2) {
                    if (x - 2 * c <= 0 && y - 2 * c <= 0) continue;
                    Object m;
                    try { m = cp.invoke(v, x, y, c); } catch (Exception ex) { continue; }
                    if (!first) sb.append(',');
                    first = false;
                    sb.append('[').append(x).append(',').append(y).append(',').append(c).append(',')
                      .append(M.getField("a").get(m)).append(',').append(M.getField("b").get(m)).append(']');
                }
        return sb.append("]}").toString();
    }

    // The raw values of a built-in table (bgblitz.cube.F: WOOLSEY, FRIEDMAN, SZABO, JACOBS).
    static String metraw(String type) throws Exception {
        Class<?> F = Class.forName("bgblitz.cube.F");
        Object z = Z.getMethod("valueOf", String.class).invoke(null, type);
        Object f = F.getMethod("a", Z).invoke(null, z);
        Field e = F.getDeclaredField("e");
        e.setAccessible(true);
        double[] v = (double[]) e.get(f);
        StringBuilder sb = new StringBuilder("{\"cmd\":\"metraw\",\"type\":").append(q(type)).append(",\"size\":").append(vSize.invoke(f)).append(",\"values\":[");
        for (int k = 0; k < v.length; k++) {
            if (k > 0) sb.append(',');
            sb.append(v[k]);
        }
        return sb.append("]}").toString();
    }

    static String mecJson(Object mec) throws Exception {
        if (mec == null) return "null";
        StringBuilder sb = new StringBuilder("{");
        for (int k = 0; k < mecFields.length; k++) {
            if (k > 0) sb.append(',');
            sb.append('"').append(MEC_NAMES[k]).append("\":").append(mecFields[k].get(mec));
        }
        return sb.append('}').toString();
    }

    static String emgJson(Object emg) throws Exception {
        return "[" + emgB.get(emg) + "," + emgC.get(emg) + "]";
    }

    static String pos(String xgid) throws Exception {
        Object[] p = position(xgid);
        Object pos = p[0];
        Object mec = ctxMec.get(p[3]);
        int who = (Integer) p[2];
        StringBuilder sb = new StringBuilder("{\"cmd\":\"pos\",\"xgid\":").append(q(xgid)).append(",\"x\":").append(who)
            .append(",\"matchLength\":").append(POS.getField("matchLength").getShort(pos))
            .append(",\"scoreGreen\":").append(POS.getField("scoreGreen").getShort(pos))
            .append(",\"scoreRed\":").append(POS.getField("scoreRed").getShort(pos))
            .append(",\"crawford\":").append(POS.getMethod("isCrawford").invoke(pos))
            .append(",\"postCrawford\":").append(POS.getMethod("isPostCrawford").invoke(pos))
            .append(",\"useCube\":").append(POS.getField("useCube").getBoolean(pos))
            .append(",\"jacoby\":").append(POS.getMethod("useJacoby").invoke(pos))
            .append(",\"cube\":").append(BOARD.getMethod("getCube").invoke(p[1]))
            .append(",\"cubeOwner\":").append(BOARD.getMethod("getCubeOwner").invoke(p[1]))
            .append(",\"board\":").append(abs(p[1]))
            .append(",\"mec\":").append(mecJson(mec));
        if (mec != null) {
            sb.append(",\"emg_x\":").append(emgJson(mecEmg.invoke(mec, who)))
              .append(",\"emg_o\":").append(emgJson(mecEmg.invoke(mec, -who)));
        }
        return sb.append('}').toString();
    }

    static String mwc(String[] a) throws Exception {
        Object[] p = position(a[1]);
        int y = Integer.parseInt(a[2]);
        Object mec = ctxMec.get(p[3]);
        Object eq = EQ.getConstructor().newInstance();
        double[] v = new double[6];
        for (int k = 0; k < 6; k++) v[k] = Double.parseDouble(a[3 + k]);
        EQ.getMethod("setWins", double.class, double.class).invoke(eq, v[0], v[3]);
        EQ.getMethod("setGammon", double.class, double.class).invoke(eq, v[1], v[4]);
        EQ.getMethod("setBackGammon", double.class, double.class).invoke(eq, v[2], v[5]);
        EQ.getMethod("calculateEquity").invoke(eq);
        double mb = (Double) mecB.invoke(mec, eq, y);
        double emg = (Double) emgA.invoke(mecEmg.invoke(mec, y), mb);
        mecA.invoke(mec, eq, y);
        return "{\"cmd\":\"mwc\"," + metTag() + "\"xgid\":" + q(a[1]) + ",\"y\":" + y + ",\"in\":[" + v[0] + "," + v[1] + "," + v[2] + "," + v[3] + "," + v[4] + "," + v[5]
            + "],\"mec\":" + mecJson(mec) + ",\"eq\":" + eqJson(eq) + ",\"mwcB\":" + mb + ",\"emgB\":" + emg + "}";
    }

    static String abs(Object board) throws Exception {
        byte[] c = (byte[]) boardC.get(board);
        StringBuilder sb = new StringBuilder("[").append(c[24]);
        for (int p = 1; p <= 24; p++) sb.append(',').append(c[24 - p]);
        return sb.append(',').append(c[25]).append(']').toString();
    }

    static String eqJson(Object eq) throws Exception {
        StringBuilder sb = new StringBuilder("{");
        for (int k = 0; k < eqFields.length; k++) {
            if (k > 0) sb.append(',');
            sb.append('"').append(EQ_NAMES[k]).append("\":").append(eqFields[k].get(eq));
        }
        return sb.append('}').toString();
    }

    // MEC.b(eq, y) and EMG(y).a(MEC.b(eq, y)): what chooseMove prunes with.
    static String extra(Object mec, Object eq, int y) throws Exception {
        if (mec == null) return "";
        double mb = (Double) mecB.invoke(mec, eq, y);
        double emg = (Double) emgA.invoke(mecEmg.invoke(mec, y), mb);
        return ",\"mwcB\":" + mb + ",\"emgB\":" + emg;
    }

    static String eval(int ply, boolean flip, String xgid) throws Exception {
        Object[] p = position(xgid);
        int who = (Integer) p[2];
        int y = flip ? -who : who;
        Object eq = EQ.getConstructor().newInstance();
        Object mec = ctxMec.get(p[3]);
        long t0 = System.nanoTime();
        evaluate.invoke(engine, p[1], who, y, eq, ply, p[3]);
        long ns = System.nanoTime() - t0;
        return "{\"cmd\":\"eval\"," + metTag() + "\"ply\":" + ply + ",\"xgid\":" + q(xgid) + ",\"x\":" + who + ",\"y\":" + y
            + ",\"board\":" + abs(p[1]) + ",\"mec\":" + mecJson(mec) + ",\"eq\":" + eqJson(eq) + extra(mec, eq, y) + ",\"ns\":" + ns + "}";
    }

    static String choose(int ply, int n, boolean flip, int d1, int d2, String xgid, boolean oneply) throws Exception {
        Object[] p = position(xgid);
        int who = (Integer) p[2];
        int y = flip ? -who : who;
        Object eq = EQ.getConstructor().newInstance();
        Object mec = ctxMec.get(p[3]);
        long t0 = System.nanoTime();
        Object[] res = oneply
            ? (Object[]) chooseMove1ply.invoke(engine, p[1], who, y, d1, d2, eq, n, p[3])
            : (Object[]) chooseMove.invoke(engine, p[1], who, y, d1, d2, eq, ply, n, p[3]);
        long ns = System.nanoTime() - t0;
        StringBuilder sb = new StringBuilder("{\"cmd\":\"").append(oneply ? "choose1" : "choose").append("\",").append(metTag()).append("\"ply\":").append(ply)
            .append(",\"n\":").append(n).append(",\"xgid\":").append(q(xgid)).append(",\"x\":").append(who).append(",\"y\":").append(y)
            .append(",\"dice\":[").append(d1).append(',').append(d2).append("],\"board\":").append(abs(p[1]))
            .append(",\"mec\":").append(mecJson(mec)).append(",\"ns\":").append(ns).append(",\"plays\":");
        if (res == null) return sb.append("null}").toString();
        sb.append('[');
        boolean first = true;
        for (Object mep : res) {
            if (!first) sb.append(',');
            first = false;
            if (mep == null) { sb.append("null"); continue; }
            Object b = boardClone.invoke(p[1]);
            applyMove.invoke(b, mepMove.get(mep));
            Object e = mepEq.get(mep);
            sb.append("{\"move\":").append(q(String.valueOf(mepMove.get(mep)))).append(",\"board\":").append(abs(b))
                .append(",\"eq\":").append(eqJson(e)).append(extra(mec, e, y)).append('}');
        }
        return sb.append("]}").toString();
    }

    static String metTag() {
        return metUse == null ? "" : "\"met\":" + q(metUse) + ",";
    }

    static String q(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n").replace("\t", " ") + "\"";
    }
}
