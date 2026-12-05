// Checker-play analysis reference oracle for the TachiAI port
// (tests/analysis.rs). Drives the installed BGBlitz 3.4.x (TachiAI6_nf via
// bgblitz.bot.tachiai.p.f(), wrapped in a bgblitz.play.TachiAIPosEvaluator)
// by reflection and prints JSON lines. Deterministic engine as in
// CubeOracle: plain forward pass, cache off, noise 0, Bebop on with
// tie-break on, ASYMETRIC cube model.
//
// Commands (stdin, one per line):
//   plays <ply> <mode> <n> <d1> <d2> <XGID> <state>
//       setSearchDepth(ply), setNumberOfBestMoves(n), then
//       getBestMoves(pos, mode) with diceRed = d1, diceGreen = d2: the list
//       an analysis shows, in its order, each play with its resulting
//       absolute board, its Equity, its CubeDecision, getCubeful() and
//       getEMG(true).
//   played <ply> <mode> <n> <k> <d1> <d2> <XGID> <state>
//       getBestMoves(pos, move, mode) where `move` is the k-th play (modulo
//       their number) of the 1-ply ranking of all plays: the play made,
//       valued with the list. "playedBoard" is its resulting board.
//   order <money|match> <k> <cubeful> <cubeless> ... (k pairs)
//       Sorts k plays carrying these values with the evaluator's own list
//       comparator (bgblitz.play.aJ, as getBestMoves does with
//       ArrayList.sort) and prints the resulting order as indices into the
//       input. <cubeful> becomes Equity.getCubeful(), <cubeless>
//       Equity.getEffectiveEquity(true): the equity in money play, the
//       match equity in match play. Values are printed as IEEE bits.
//   <mode>: PosEvaluator.MODE_CUBEFUL (1) | MODE_CALC_EMG (4).
//   <state> = money <jacoby 0|1> <cube> <owner 0|x|o>
//           | match <len> <awayX> <awayY> <crawford 0|1> <cube> <owner 0|x|o>
//       owner: 0 centred, x side on roll, o opponent.
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;

public final class AnalysisOracle {
    static Object engine, evaluator;
    static Class<?> O, BOARD, EQ, POS, XGID, TPE, CD, MOVE, MEP;
    static Field[] eqFields;
    static final String[] EQ_NAMES = {"equity", "myWins", "myGammon", "myBackGammon", "oppWins", "oppGammon", "oppBackGammon", "stdDeviation", "matchEquity", "useMatchEquity"};
    static final String[] CD_NAMES = {"f", "g", "h", "i", "j", "k", "l", "c"};
    static final String[] CD_LABELS = {"noDouble", "doubleTake", "doublePass", "cubeless", "cubeful", "action", "response", "close"};

    public static void main(String[] args) throws Exception {
        Class.forName("fbut.neuralnet.g").getField("a").setBoolean(null, true);
        O = Class.forName("bgblitz.bot.tachiai.o");
        BOARD = Class.forName("bgblitz.Board");
        EQ = Class.forName("bgblitz.bot.Equity");
        POS = Class.forName("bgblitz.Position");
        XGID = Class.forName("bgblitz.XGID");
        TPE = Class.forName("bgblitz.play.TachiAIPosEvaluator");
        CD = Class.forName("bgblitz.cube.CubeDecision");
        MOVE = Class.forName("bgblitz.Move");
        MEP = Class.forName("bgblitz.play.MoveEquityPair");
        engine = Class.forName("bgblitz.bot.tachiai.p").getMethod("f").invoke(null);
        eqFields = new Field[EQ_NAMES.length];
        for (int k = 0; k < EQ_NAMES.length; k++) {
            eqFields[k] = EQ.getDeclaredField(EQ_NAMES[k]);
            eqFields[k].setAccessible(true);
        }
        Class<?> E = Class.forName("bgblitz.cube.e");
        Class.forName("bgblitz.cube.b").getMethod("a", E).invoke(null, E.getField("b").get(null));
        evaluator = TPE.getConstructor(O).newInstance(engine);
        // TachiAIPosEvaluator.a(o) reads the "bebop usedByEval" preference.
        O.getMethod("setUseCache", boolean.class).invoke(engine, false);
        O.getMethod("setNoise", double.class).invoke(engine, 0.0);
        O.getMethod("setUseBebop", boolean.class).invoke(engine, true);
        Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class).invoke(null, true);

        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) continue;
            String[] a = line.split("\\s+");
            try {
                switch (a[0]) {
                    case "plays" -> System.out.println(plays(a, false));
                    case "played" -> System.out.println(plays(a, true));
                    case "order" -> System.out.println(order(a));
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

    // Applies <state> starting at a[i] (as CubeOracle.state).
    static void state(Object pos, int x, String[] a, int i, StringBuilder js) throws Exception {
        int cube;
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
        }
        int owner = o.equals("0") ? 0 : o.equals("x") ? x : -x;
        // Position keeps its own copy of the cube, which getBestMoves reads.
        POS.getMethod("setCube", int.class).invoke(pos, cube);
        POS.getMethod("setCubeOwner", int.class).invoke(pos, owner);
        js.append(",\"cube\":").append(cube).append(",\"owner\":").append(q(o));
    }

    static String plays(String[] a, boolean played) throws Exception {
        int ply = Integer.parseInt(a[1]), mode = Integer.parseInt(a[2]), n = Integer.parseInt(a[3]);
        int i = played ? 5 : 4;
        int d1 = Integer.parseInt(a[i]), d2 = Integer.parseInt(a[i + 1]);
        String xgid = a[i + 2];
        Object pos = POS.getConstructor(XGID).newInstance(XGID.getConstructor(String.class).newInstance(xgid));
        POS.getField("diceRed").setShort(pos, (short) d1);
        POS.getField("diceGreen").setShort(pos, (short) d2);
        int x = POS.getField("whosOn").getShort(pos);
        StringBuilder js = new StringBuilder();
        state(pos, x, a, i + 3, js);
        Object start = POS.getMethod("getPosBoard").invoke(pos);

        Object move = null;
        String playedBoard = "null";
        if (played) {
            TPE.getMethod("setSearchDepth", int.class).invoke(evaluator, 1);
            TPE.getMethod("setNumberOfBestMoves", int.class).invoke(evaluator, 10000);
            List<?> all = (List<?>) TPE.getMethod("getBestMoves", POS, int.class).invoke(evaluator, pos, 0);
            if (all != null && !all.isEmpty()) {
                move = MEP.getField("move").get(all.get(Integer.parseInt(a[4]) % all.size()));
                playedBoard = after(start, move);
            }
        }
        TPE.getMethod("setSearchDepth", int.class).invoke(evaluator, ply);
        TPE.getMethod("setNumberOfBestMoves", int.class).invoke(evaluator, n);
        long t0 = System.nanoTime();
        List<?> list = (List<?>) (played
            ? TPE.getMethod("getBestMoves", POS, MOVE, int.class).invoke(evaluator, pos, move, mode)
            : TPE.getMethod("getBestMoves", POS, int.class).invoke(evaluator, pos, mode));
        long ns = System.nanoTime() - t0;

        StringBuilder sb = new StringBuilder("{\"cmd\":\"").append(a[0]).append("\",\"ply\":").append(ply).append(",\"mode\":").append(mode)
            .append(",\"n\":").append(n).append(",\"xgid\":").append(q(xgid)).append(",\"x\":").append(x)
            .append(",\"dice\":[").append(d1).append(',').append(d2).append("],\"board\":").append(abs(start)).append(js)
            .append(",\"playedBoard\":").append(playedBoard).append(",\"ns\":").append(ns).append(",\"plays\":");
        if (list == null) return sb.append("null}").toString();
        sb.append('[');
        boolean first = true;
        for (Object mep : list) {
            if (!first) sb.append(',');
            first = false;
            Object m = MEP.getField("move").get(mep);
            Object eq = MEP.getField("eq").get(mep);
            sb.append("{\"move\":").append(q(String.valueOf(m))).append(",\"board\":").append(after(start, m))
                .append(",\"eq\":").append(eqJson(eq))
                .append(",\"cubeful\":").append(num(EQ.getMethod("getCubeful").invoke(eq)))
                .append(",\"emg\":").append(num(EQ.getMethod("getEMG", boolean.class).invoke(eq, true)))
                .append(",\"cd\":").append(cdJson(EQ.getMethod("getCubeDecision").invoke(eq))).append('}');
        }
        return sb.append("]}").toString();
    }

    @SuppressWarnings("unchecked")
    static String order(String[] a) throws Exception {
        boolean match = a[1].equals("match");
        int k = Integer.parseInt(a[2]);
        // The comparator getBestMoves sorts its list with.
        Field lf = TPE.getDeclaredField("l");
        lf.setAccessible(true);
        Comparator<Object> comparator = (Comparator<Object>) lf.get(evaluator);
        Field cubefulField = CD.getDeclaredField("j");
        cubefulField.setAccessible(true);
        List<Object> input = new ArrayList<>();
        StringBuilder values = new StringBuilder();
        for (int n = 0; n < k; n++) {
            double cubeful = Double.parseDouble(a[3 + 2 * n]), cubeless = Double.parseDouble(a[4 + 2 * n]);
            Object eq = EQ.getConstructor().newInstance();
            eqFields[match ? 8 : 0].setDouble(eq, cubeless);
            eqFields[9].setBoolean(eq, match);
            Object cd = CD.getConstructor().newInstance();
            cubefulField.setDouble(cd, cubeful);
            EQ.getMethod("setCubeDecision", CD).invoke(eq, cd);
            if ((double) EQ.getMethod("getCubeful").invoke(eq) != cubeful
                    || (double) EQ.getMethod("getEffectiveEquity", boolean.class).invoke(eq, true) != cubeless) {
                throw new IllegalStateException("Equity does not return the values set");
            }
            input.add(MEP.getConstructor(MOVE, EQ).newInstance(null, eq));
            values.append(n == 0 ? "" : ",").append('[').append(Long.toUnsignedString(Double.doubleToRawLongBits(cubeful)))
                .append(',').append(Long.toUnsignedString(Double.doubleToRawLongBits(cubeless))).append(']');
        }
        ArrayList<Object> sorted = new ArrayList<>(input);
        sorted.sort(comparator);
        StringBuilder sb = new StringBuilder("{\"cmd\":\"order\",\"match\":").append(match)
            .append(",\"comparator\":").append(q(comparator.getClass().getName()))
            .append(",\"values\":[").append(values).append("],\"order\":[");
        for (int n = 0; n < k; n++) {
            Object mep = sorted.get(n);
            int index = -1;
            for (int m = 0; m < k; m++) if (input.get(m) == mep) index = m;
            sb.append(n == 0 ? "" : ",").append(index);
        }
        return sb.append("]}").toString();
    }

    static String after(Object start, Object move) throws Exception {
        Object b = BOARD.getMethod("clone").invoke(start);
        BOARD.getMethod("a", MOVE).invoke(b, move);
        return abs(b);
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

    // JSON has no NaN/Infinity: those are written as strings.
    static String num(Object v) {
        if (v instanceof Double d && (d.isNaN() || d.isInfinite())) return q(d.toString());
        return String.valueOf(v);
    }

    static String q(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "\\n").replace("\t", " ") + "\"";
    }
}
