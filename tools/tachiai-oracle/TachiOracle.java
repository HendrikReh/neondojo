// Reference oracle for the TachiAI port: drives the locally installed BGBlitz
// engine through reflection and prints ground truth as JSON lines.
//
// Commands (one per stdin line):
//   raw <XGID>   1-ply evaluation of the position for the side on roll:
//                board counts, the network that ran, its inputs and outputs,
//                and the resulting Equity.
//   flip <XGID>  the same, with the Equity reported for the other side (y).
//   nets         the loaded networks with their dimensions.
//   moves <XGID> <d1> <d2>  BGBlitz's legal plays for the side on roll, in
//                generation order, as absolute boards (index p = White's
//                point p, 0 = Black's bar, 25 = White's bar, White positive).
//   bebop on|off           switch the Bebop bearoff database (setUseBebop).
//   bebop-tiebreak on|off  set Bebop's tie-break flag (bgblitz.bebop.c.C).
//                          It defaults to "not plain forward pass", so it is
//                          off here unless switched on, and on in the app.
//   bebop-index            Bebop's position-index table.
// Settings commands print nothing; every row records the Bebop settings.
//
// TACHIAI_ORACLE_FORWARD=app leaves BGBlitz's own forward pass in place (as
// in the app) instead of the plain one; rows then carry no net or inputs.
//
// It reads BGBlitz internals whose names are obfuscated; if a BGBlitz update
// renames them, this tool fails loudly instead of returning wrong data.
// Build and run it with tools/tachiai-oracle/run.sh.

import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.List;

public final class TachiOracle {
    private static Object engine;
    private static final List<Object> nets = new ArrayList<>();
    private static final List<String> netNames = new ArrayList<>();
    private static final boolean plain = !"app".equals(System.getenv("TACHIAI_ORACLE_FORWARD"));
    private static boolean useBebop;

    public static void main(String[] args) throws Exception {
        init();
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        String line;
        while ((line = in.readLine()) != null) {
            line = line.trim();
            if (line.isEmpty() || line.startsWith("#")) {
                continue;
            }
            try {
                if (line.equals("nets")) {
                    System.out.println(netsJson());
                } else if (line.equals("table")) {
                    System.out.println(tableJson());
                } else if (line.startsWith("raw ")) {
                    System.out.println(raw(line.substring(4).trim(), false));
                } else if (line.startsWith("flip ")) {
                    System.out.println(raw(line.substring(5).trim(), true));
                } else if (line.startsWith("moves ")) {
                    String[] a = line.split(" ");
                    System.out.println(moves(a[1], Integer.parseInt(a[2]), Integer.parseInt(a[3])));
                } else if (line.startsWith("bebop ")) {
                    useBebop = line.endsWith(" on");
                    Class.forName("bgblitz.bot.tachiai.o").getMethod("setUseBebop", boolean.class)
                        .invoke(engine, useBebop);
                } else if (line.startsWith("bebop-tiebreak ")) {
                    Class.forName("bgblitz.bebop.c").getMethod("a", boolean.class)
                        .invoke(null, line.endsWith(" on"));
                } else if (line.equals("bebop-index")) {
                    Field h = Class.forName("bgblitz.bebop.j").getDeclaredField("h");
                    h.setAccessible(true);
                    System.out.println("{\"bebop_index\":" + java.util.Arrays.deepToString((int[][]) h.get(null)) + "}");
                } else {
                    System.out.println("{\"error\":\"unknown command\"}");
                }
            } catch (Throwable t) {
                while (t instanceof java.lang.reflect.InvocationTargetException && t.getCause() != null) {
                    t = t.getCause();
                }
                System.out.println("{\"error\":" + quote(t.toString()) + "}");
            }
            System.out.flush();
        }
        System.exit(0);
    }

    private static void init() throws Exception {
        // Force the plain (non-incremental) Java forward pass so that the
        // network's input array holds the complete input vector afterwards.
        if (plain) {
            Class<?> netBase = Class.forName("fbut.neuralnet.g");
            netBase.getField("a").setBoolean(null, true);
        }

        Class<?> factory = Class.forName("bgblitz.bot.tachiai.p");
        engine = factory.getMethod("f").invoke(null);
        Class<?> engineIface = Class.forName("bgblitz.bot.tachiai.o");
        engineIface.getMethod("setUseCache", boolean.class).invoke(engine, false);
        engineIface.getMethod("setNoise", double.class).invoke(engine, 0.0);
        Method getNet = engineIface.getMethod("getNet", int.class);
        Method getNetName = engineIface.getMethod("getNetName", int.class);
        for (int k = 0; k < 32; k++) {
            Object net;
            String name;
            try {
                net = getNet.invoke(engine, k);
                name = (String) getNetName.invoke(engine, k);
            } catch (Exception e) {
                break;
            }
            if (net == null) {
                break;
            }
            nets.add(net);
            netNames.add(name);
        }
    }

    private static Field netField(String name) throws Exception {
        Field f = Class.forName("fbut.neuralnet.g").getDeclaredField(name);
        f.setAccessible(true);
        return f;
    }

    private static String netsJson() throws Exception {
        StringBuilder sb = new StringBuilder("{\"engine\":");
        sb.append(quote(engine.getClass().getName())).append(",\"nets\":[");
        for (int k = 0; k < nets.size(); k++) {
            Object net = nets.get(k);
            if (k > 0) {
                sb.append(',');
            }
            Field file = netField("v");
            Object path = file.get(net);
            sb.append("{\"index\":").append(k)
                .append(",\"name\":").append(quote(netNames.get(k)))
                .append(",\"class\":").append(quote(net.getClass().getName()))
                .append(",\"file\":").append(quote(String.valueOf(path)))
                .append(",\"inputs\":").append(netField("e").getInt(net))
                .append(",\"hidden\":").append(netField("d").getInt(net))
                .append(",\"outputs\":").append(netField("f").getInt(net))
                .append('}');
        }
        return sb.append("]}").toString();
    }

    /** The activation table the networks use, plus exp() under both Java variants. */
    private static String tableJson() throws Exception {
        Method factory = Class.forName("fbut.neuralnet.b").getDeclaredMethod("a");
        factory.setAccessible(true);
        Object activation = factory.invoke(null);
        Class<?> table = Class.forName("fbut.math.b");
        StringBuilder sb = new StringBuilder("{\"class\":").append(quote(activation.getClass().getName()));
        for (String name : new String[] {"f", "g", "h", "i"}) {
            Field f = table.getDeclaredField(name);
            f.setAccessible(true);
            sb.append(",\"").append(name).append("\":").append(array((double[]) f.get(activation)));
        }
        Field knots = table.getDeclaredField("f");
        knots.setAccessible(true);
        double[] x = (double[]) knots.get(activation);
        double[] mathExp = new double[x.length];
        double[] strictExp = new double[x.length];
        for (int k = 0; k < x.length; k++) {
            mathExp[k] = Math.exp(-x[k]);
            strictExp[k] = StrictMath.exp(-x[k]);
        }
        sb.append(",\"math_exp\":").append(array(mathExp));
        sb.append(",\"strict_exp\":").append(array(strictExp));
        return sb.append('}').toString();
    }

    private static String moves(String xgid, int d1, int d2) throws Exception {
        Class<?> xgidClass = Class.forName("bgblitz.XGID");
        Class<?> positionClass = Class.forName("bgblitz.Position");
        Object position = positionClass.getConstructor(xgidClass)
            .newInstance(xgidClass.getConstructor(String.class).newInstance(xgid));
        Object board = positionClass.getField("board").get(position);
        int who = positionClass.getField("whosOn").getShort(position);
        Class<?> boardClass = Class.forName("bgblitz.Board");
        Class<?> moveClass = Class.forName("bgblitz.Move");
        List<Object> plays = new ArrayList<>();
        int count = (int) boardClass.getMethod("a", int.class, int.class, int.class, List.class)
            .invoke(board, who, d1, d2, plays);
        Method apply = boardClass.getMethod("a", moveClass);
        Method at = boardClass.getMethod("at", int.class, int.class);
        StringBuilder sb = new StringBuilder("{\"xgid\":").append(quote(xgid));
        sb.append(",\"who\":").append(who).append(",\"dice\":[").append(d1).append(',').append(d2).append(']');
        sb.append(",\"count\":").append(count).append(",\"moves\":[");
        for (int k = 0; k < count; k++) {
            // Board.a(Move) changes the board it is called on; play on a copy.
            Object copy = boardClass.getConstructor().newInstance();
            boardClass.getMethod("a", boardClass).invoke(copy, board);
            Object after = apply.invoke(copy, plays.get(k));
            if (k > 0) {
                sb.append(',');
            }
            sb.append('[').append(at.invoke(after, -1, 25));
            for (int p = 1; p <= 24; p++) {
                sb.append(',').append(at.invoke(after, 1, p));
            }
            sb.append(',').append(at.invoke(after, 1, 25)).append(']');
        }
        return sb.append("]}").toString();
    }

    private static boolean bebopTiebreak() throws Exception {
        Field c = Class.forName("bgblitz.bebop.c").getDeclaredField("C");
        c.setAccessible(true);
        return c.getBoolean(null);
    }

    private static String raw(String xgid, boolean flip) throws Exception {
        Class<?> xgidClass = Class.forName("bgblitz.XGID");
        Class<?> positionClass = Class.forName("bgblitz.Position");
        Object position = positionClass.getConstructor(xgidClass)
            .newInstance(xgidClass.getConstructor(String.class).newInstance(xgid));
        Object board = positionClass.getField("board").get(position);
        int who = positionClass.getField("whosOn").getShort(position);

        Field inputs = netField("i");
        Field outputs = netField("k");
        for (Object net : nets) {
            double[] in = (double[]) inputs.get(net);
            java.util.Arrays.fill(in, Double.NaN);
        }

        Class<?> equityClass = Class.forName("bgblitz.bot.Equity");
        Object equity = equityClass.getConstructor().newInstance();
        Class<?> ctxClass = Class.forName("bgblitz.bot.tachiai.c");
        Object ctx = ctxClass.getConstructor(positionClass).newInstance(position);
        Class<?> boardClass = Class.forName("bgblitz.Board");
        Class.forName("bgblitz.bot.tachiai.o")
            .getMethod("evaluate", boardClass, int.class, int.class, equityClass, int.class, ctxClass)
            .invoke(engine, board, who, flip ? -who : who, equity, 1, ctx);

        StringBuilder sb = new StringBuilder("{\"xgid\":").append(quote(xgid));
        sb.append(",\"who\":").append(who).append(",\"y\":").append(flip ? -who : who);
        sb.append(",\"bebop\":").append(useBebop).append(",\"tiebreak\":").append(bebopTiebreak());
        sb.append(",\"forward\":").append(quote(plain ? "plain" : "app"));
        Method at = boardClass.getMethod("at", int.class, int.class);
        sb.append(",\"own\":").append(points(at, board, who));
        sb.append(",\"opp\":").append(points(at, board, -who));
        sb.append(",\"equity\":{");
        Method wins = equityClass.getMethod("getWins", boolean.class);
        Method gammon = equityClass.getMethod("getGammon", boolean.class);
        Method backgammon = equityClass.getMethod("getBackGammon", boolean.class);
        sb.append("\"win\":").append(wins.invoke(equity, true))
            .append(",\"gammon\":").append(gammon.invoke(equity, true))
            .append(",\"backgammon\":").append(backgammon.invoke(equity, true))
            .append(",\"lose\":").append(wins.invoke(equity, false))
            .append(",\"gammon_lost\":").append(gammon.invoke(equity, false))
            .append(",\"backgammon_lost\":").append(backgammon.invoke(equity, false))
            .append(",\"equity\":").append(equityClass.getMethod("calculateEquity").invoke(equity))
            .append('}');
        if (!plain) {
            return sb.append('}').toString();
        }
        int used = -1;
        for (int k = 0; k < nets.size(); k++) {
            double[] in = (double[]) inputs.get(nets.get(k));
            if (!Double.isNaN(in[0])) {
                if (used >= 0) {
                    throw new IllegalStateException("more than one network ran");
                }
                used = k;
            }
        }
        sb.append(",\"net\":").append(used);
        if (used >= 0) {
            Object net = nets.get(used);
            sb.append(",\"inputs\":").append(array((double[]) inputs.get(net)));
            // TachiAI adjusts the network's output array in place after the
            // forward pass; record that, then re-run the network for its raw output.
            sb.append(",\"adjusted\":").append(array(((double[]) outputs.get(net)).clone()));
            double[] rawOutputs = (double[]) Class.forName("fbut.neuralnet.g").getMethod("j").invoke(net);
            sb.append(",\"outputs\":").append(array(rawOutputs.clone()));
        }
        return sb.append('}').toString();
    }

    private static String points(Method at, Object board, int color) throws Exception {
        StringBuilder sb = new StringBuilder("[");
        for (int p = 0; p <= 25; p++) {
            if (p > 0) {
                sb.append(',');
            }
            sb.append(at.invoke(board, color, p));
        }
        return sb.append(']').toString();
    }

    private static String array(double[] values) {
        StringBuilder sb = new StringBuilder("[");
        for (int i = 0; i < values.length; i++) {
            if (i > 0) {
                sb.append(',');
            }
            sb.append(Double.toString(values[i]));
        }
        return sb.append(']').toString();
    }

    private static String quote(String s) {
        return "\"" + s.replace("\\", "\\\\").replace("\"", "\\\"") + "\"";
    }
}
