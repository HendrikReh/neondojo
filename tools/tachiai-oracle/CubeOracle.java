// Cube-decision reference oracle for the TachiAI port. Drives the installed
// BGBlitz 3.4.x (TachiAI6_nf via bgblitz.bot.tachiai.p.f(), wrapped in a
// bgblitz.play.TachiAIPosEvaluator) by reflection and prints JSON lines.
// Deterministic engine: plain forward pass, cache off, noise 0, Bebop on with
// tie-break on (as Oracle3 of the search port).
//
// Commands (stdin, one per line):
//   model simple|asym
//       bgblitz.cube.b.a(e.a|e.b) (SIMPLE / ASYMETRIC Janowski parameters),
//       then a fresh TachiAIPosEvaluator (its JCube is built from the static
//       parameters at construction). Default: asym (what the GUI sets at
//       start-up, bgblitz.h.d offset 2070).
//   cube <ply> <XGID> <state>
//       evalPosition(pos, true, 0) with setSearchDepth(ply): the cubeless
//       Equity of `ply`-deep evaluate (x = y = side on roll) and the
//       CubeDecision of calcCubefulEquity. Dice are cleared.
//   cubeq <XGID> <state> <equity> <W> <G> <BG> <L> <GL> <BGL> <sd>
//       calcCubefulEquity(pos, eq) on a given cubeless Equity (view = side on
//       roll; match: matchEquity from Equity.calcMatchEquity(Position)).
//   <state> = money <jacoby 0|1> <cube> <owner 0|x|o>
//           | match <len> <awayX> <awayY> <crawford 0|1> <cube> <owner 0|x|o>
//       owner: 0 centred, x side on roll, o opponent.
//   met <n>     the JCube's MET: pre-Crawford b(i,j), i,j = 1..n, and
//               post-Crawford a(1,j), a(j,1) (n <= table size: larger
//               arguments regrow bgblitz.cube.k's table).
//   config      JCube parameters.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.lang.reflect.Method;

public final class CubeOracle {
    static Object engine, evaluator;
    static Class<?> O, BOARD, EQ, POS, XGID, TPE, CD, JC, V;
    static Field[] eqFields;
    static final String[] EQ_NAMES = {"equity", "myWins", "myGammon", "myBackGammon", "oppWins", "oppGammon", "oppBackGammon", "stdDeviation", "matchEquity", "useMatchEquity"};
    static final String[] CD_NAMES = {"f", "g", "h", "i", "j", "k", "l", "c", "d", "e"};
    static final String[] CD_LABELS = {"noDouble", "doubleTake", "doublePass", "cubeless", "cubeful", "action", "response", "close", "d", "e"};
    static final String[] JC_NAMES = {"c", "d", "e", "f", "a", "i", "j", "k", "l", "o", "n", "q"};

    public static void main(String[] args) throws Exception {
        Class.forName("fbut.neuralnet.g").getField("a").setBoolean(null, true);
        O = Class.forName("bgblitz.bot.tachiai.o");
        BOARD = Class.forName("bgblitz.Board");
        EQ = Class.forName("bgblitz.bot.Equity");
        POS = Class.forName("bgblitz.Position");
        XGID = Class.forName("bgblitz.XGID");
        TPE = Class.forName("bgblitz.play.TachiAIPosEvaluator");
        CD = Class.forName("bgblitz.cube.CubeDecision");
        JC = Class.forName("bgblitz.cube.JCube");
        V = Class.forName("bgblitz.cube.v");
        engine = Class.forName("bgblitz.bot.tachiai.p").getMethod("f").invoke(null);
        eqFields = new Field[EQ_NAMES.length];
        for (int k = 0; k < EQ_NAMES.length; k++) {
            eqFields[k] = EQ.getDeclaredField(EQ_NAMES[k]);
            eqFields[k].setAccessible(true);
        }
        setModel("asym");

        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] a = line.split("\\s+");
            try {
                switch (a[0]) {
                    case "model" -> { setModel(a[1]); System.out.println("{\"model\":" + q(a[1]) + "}"); }
                    case "cube" -> System.out.println(cube(Integer.parseInt(a[1]), a[2], a, 3, null));
                    case "cubeq" -> System.out.println(cube(0, a[1], a, 2, a));
                    case "met" -> System.out.println(met(Integer.parseInt(a[1])));
                    case "config" -> System.out.println("{\"config\":" + jcube() + "}");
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

    static void setModel(String m) throws Exception {
        Class<?> E = Class.forName("bgblitz.cube.e");
        Object e = E.getField(m.equals("simple") ? "a" : "b").get(null);
        Class.forName("bgblitz.cube.b").getMethod("a", E).invoke(null, e);
        evaluator = TPE.getConstructor(O).newInstance(engine);
        // TachiAIPosEvaluator.a(o) reads the "bebop usedByEval" preference.
        O.getMethod("setUseCache", boolean.class).invoke(engine, false);
        O.getMethod("setNoise", double.class).invoke(engine, 0.0);
        O.getMethod("setUseBebop", boolean.class).invoke(engine, true);
        Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, true);
    }

    static Object jcubeObj() throws Exception {
        Field d = TPE.getDeclaredField("d");
        d.setAccessible(true);
        return d.get(evaluator);
    }

    static String jcube() throws Exception {
        Object jc = jcubeObj();
        StringBuilder sb = new StringBuilder("{");
        for (int k = 0; k < JC_NAMES.length; k++) {
            Field f = JC.getDeclaredField(JC_NAMES[k]);
            f.setAccessible(true);
            if (k > 0) sb.append(',');
            sb.append('"').append(JC_NAMES[k]).append("\":").append(num(f.get(jc)));
        }
        Field p = JC.getDeclaredField("p");
        p.setAccessible(true);
        sb.append(",\"met\":").append(q(String.valueOf(p.get(jc)))).append(",\"metClass\":").append(q(p.get(jc).getClass().getName()));
        return sb.append('}').toString();
    }

    // Applies <state> starting at a[i]; returns the index after it.
    static int state(Object pos, int x, String[] a, int i, StringBuilder js) throws Exception {
        Object board = POS.getField("board").get(pos);
        int cube, owner;
        String o;
        if (a[i].equals("money")) {
            boolean jac = a[i + 1].equals("1");
            cube = Integer.parseInt(a[i + 2]);
            o = a[i + 3];
            POS.getField("matchLength").setShort(pos, (short) 0);
            POS.getField("scoreRed").setShort(pos, (short) 0);
            POS.getField("scoreGreen").setShort(pos, (short) 0);
            POS.getField("crawford").setBoolean(pos, false);
            POS.getField("jacoby").setBoolean(pos, jac);
            js.append(",\"money\":true,\"jacoby\":").append(jac);
            i += 4;
        } else {
            int len = Integer.parseInt(a[i + 1]), ax = Integer.parseInt(a[i + 2]), ay = Integer.parseInt(a[i + 3]);
            boolean craw = a[i + 4].equals("1");
            cube = Integer.parseInt(a[i + 5]);
            o = a[i + 6];
            // JCube: x == -1 -> awayX = len - scoreGreen; else len - scoreRed.
            int scoreX = len - ax, scoreY = len - ay;
            POS.getField("matchLength").setShort(pos, (short) len);
            POS.getField(x == -1 ? "scoreGreen" : "scoreRed").setShort(pos, (short) scoreX);
            POS.getField(x == -1 ? "scoreRed" : "scoreGreen").setShort(pos, (short) scoreY);
            POS.getField("crawford").setBoolean(pos, craw);
            POS.getField("jacoby").setBoolean(pos, false);
            js.append(",\"money\":false,\"len\":").append(len).append(",\"awayX\":").append(ax).append(",\"awayY\":").append(ay)
                .append(",\"crawford\":").append(craw).append(",\"gameState\":").append(q(String.valueOf(POS.getMethod("getGameState").invoke(pos))));
            i += 7;
        }
        owner = o.equals("0") ? 0 : o.equals("x") ? x : -x;
        BOARD.getMethod("setCube", int.class).invoke(board, cube);
        BOARD.getMethod("setCubeOwner", int.class).invoke(board, owner);
        js.append(",\"cube\":").append(cube).append(",\"owner\":").append(q(o));
        return i;
    }

    static String cube(int ply, String xgid, String[] a, int i, String[] synth) throws Exception {
        Object pos = POS.getConstructor(XGID).newInstance(XGID.getConstructor(String.class).newInstance(xgid));
        POS.getField("diceRed").setShort(pos, (short) 0);
        POS.getField("diceGreen").setShort(pos, (short) 0);
        int x = POS.getField("whosOn").getShort(pos);
        StringBuilder js = new StringBuilder();
        int next = state(pos, x, a, i, js);
        Object eq;
        long t0 = System.nanoTime();
        if (synth == null) {
            TPE.getMethod("setSearchDepth", int.class).invoke(evaluator, ply);
            eq = TPE.getMethod("evalPosition", POS, boolean.class, int.class).invoke(evaluator, pos, true, 0);
        } else {
            eq = EQ.getConstructor().newInstance();
            for (int k = 0; k < 8; k++) eqFields[k].setDouble(eq, Double.parseDouble(synth[next + k]));
            if ((Boolean) POS.getMethod("isMatch").invoke(pos)) EQ.getMethod("calcMatchEquity", POS).invoke(eq, pos);
            TPE.getMethod("calcCubefulEquity", POS, EQ).invoke(evaluator, pos, eq);
        }
        long ns = System.nanoTime() - t0;
        Object cd = EQ.getMethod("getCubeDecision").invoke(eq);
        StringBuilder sb = new StringBuilder("{\"cmd\":\"").append(synth == null ? "cube" : "cubeq").append("\",\"ply\":").append(ply)
            .append(",\"xgid\":").append(q(xgid)).append(",\"x\":").append(x).append(",\"board\":").append(abs(POS.getField("board").get(pos))).append(js)
            .append(",\"eq\":").append(eqJson(eq)).append(",\"cd\":").append(cdJson(cd))
            .append(",\"jcube\":").append(jcube()).append(",\"ns\":").append(ns).append('}');
        return sb.toString();
    }

    static String abs(Object board) throws Exception {
        Field cf = BOARD.getDeclaredField("c");
        cf.setAccessible(true);
        byte[] c = (byte[]) cf.get(board);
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

    static String cdJson(Object cd) throws Exception {
        if (cd == null) return "null";
        StringBuilder sb = new StringBuilder("{");
        for (int k = 0; k < CD_NAMES.length; k++) {
            Field f = CD.getDeclaredField(CD_NAMES[k]);
            f.setAccessible(true);
            Object v = f.get(cd);
            if (k > 0) sb.append(',');
            sb.append('"').append(CD_LABELS[k]).append("\":");
            if (v instanceof Enum<?> en) sb.append(q(en.name()));
            else sb.append(num(v));
        }
        return sb.append('}').toString();
    }

    static String met(int len) throws Exception {
        Field p = JC.getDeclaredField("p");
        p.setAccessible(true);
        Object v = p.get(jcubeObj());
        Method pre = V.getMethod("b", int.class, int.class), post = V.getMethod("a", int.class, int.class);
        StringBuilder sb = new StringBuilder("{\"met\":").append(q(String.valueOf(v))).append(",\"len\":").append(len).append(",\"pre\":[");
        for (int i = 1; i <= len; i++) {
            if (i > 1) sb.append(',');
            sb.append('[');
            for (int j = 1; j <= len; j++) {
                if (j > 1) sb.append(',');
                sb.append(val(pre, v, i, j));
            }
            sb.append(']');
        }
        sb.append("],\"postX1\":[");
        for (int j = 1; j <= len; j++) sb.append(j > 1 ? "," : "").append(val(post, v, 1, j));
        sb.append("],\"postY1\":[");
        for (int j = 1; j <= len; j++) sb.append(j > 1 ? "," : "").append(val(post, v, j, 1));
        return sb.append("]}").toString();
    }

    static String val(Method m, Object v, int i, int j) {
        try {
            return String.valueOf(m.invoke(v, i, j));
        } catch (Throwable t) {
            return "null";
        }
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
