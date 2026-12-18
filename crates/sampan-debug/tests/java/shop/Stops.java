package shop;

import static java.lang.Math.max;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.CountDownLatch;
import java.util.function.IntSupplier;
import java.util.stream.Collectors;

/** What the tests of the debugger stop in. A comment such as "@add" names a line. */
public class Stops extends Base {
    static int calls = 0;
    private static final String TITLE = "stops";

    private final String name;
    private int total;
    private final Map<String, Integer> prices = new LinkedHashMap<>();
    private Integer boxed = 41;
    private int[] data = {1, 2, 3};
    private Color color = Color.GREEN;

    enum Color {
        RED,
        GREEN {
            @Override
            boolean isNice() {
                return true;
            }
        };

        boolean isNice() {
            return false;
        }
    }

    static class Item {
        final String id;
        private double price;

        Item(String id, double price) {
            this.id = id;
            this.price = price;
        }

        static Item of(String id) {
            return new Item(id, 1.5);
        }

        @Override
        public String toString() {
            return "Item " + id + " at " + price;
        }
    }

    class Inner {
        int get() {
            return total + 1; // @inner
        }
    }

    Stops(String name) { // @constructor
        this.name = name;
        prices.put("pen", 3);
        prices.put("ink", 12);
    }

    private int add(int a, int b) { // @add-declaration
        calls++;
        int sum = a + b; // @add
        return sum; // @add-return
    }

    private static String describe(Object o) {
        return "object " + o;
    }

    private static String describe(String s) {
        return "text " + s;
    }

    private static String describe(int i) {
        return "int " + i;
    }

    private static String join(String separator, Object... parts) {
        return Arrays.stream(parts).map(String::valueOf).collect(Collectors.joining(separator));
    }

    private static int fail(String message) {
        throw new IllegalStateException(message);
    }

    private static int slow() throws InterruptedException {
        Thread.sleep(12_000);
        return 1;
    }

    int loop(List<Integer> numbers) {
        int all = 0;
        for (int n : numbers) {
            all += n; // @loop
        }
        return all; // @after-loop
    }

    int stream(List<Integer> numbers) {
        int factor = 2;
        List<Integer> doubled = numbers.stream().map(n -> n * factor).collect(Collectors.toList()); // @stream
        numbers.forEach(n -> {
            int half = n / factor; // @lambda
            calls += half; // @lambda-end
        });
        return doubled.size(); // @after-stream
    }

    int nested() {
        int base = 10;
        IntSupplier supplier = new IntSupplier() {
            int own = 5;

            @Override
            public int getAsInt() {
                return base + own + total; // @anonymous
            }
        };
        return supplier.getAsInt() + new Inner().get();
    }

    void fields() {
        total = 5; // @field
        total = 5;
        total = 7; // @field-again
    }

    int calls() {
        int result = add(add(1, 2), max(3, 4)); // @calls
        return result; // @after-calls
    }

    void exceptions() {
        try {
            fail("first"); // @throws
        } catch (IllegalStateException e) {
            calls++;
        }
        try {
            Integer.parseInt("x"); // @parses
        } catch (NumberFormatException e) {
            calls++;
        }
    }

    static void threads() throws InterruptedException {
        CountDownLatch done = new CountDownLatch(2);
        for (int i = 0; i < 2; i++) {
            int number = i;
            new Thread(() -> {
                work(number);
                done.countDown();
            }, "worker-" + i).start();
        }
        done.await();
        calls = 100; // @after-threads
    }

    /** Another thread starts, and stops, while this one makes a slow step. */
    static void handOff() throws InterruptedException {
        CountDownLatch go = new CountDownLatch(1);
        Thread other = new Thread(() -> {
            try {
                go.await();
            } catch (InterruptedException e) {
                return;
            }
            work(1);
        }, "worker-1");
        other.start();
        long slow = 300; // @hand-off
        go.countDown(); Thread.sleep(slow);
        calls += 1;
        other.join();
    }

    static void work(int number) {
        int twice = number * 2; // @work
        calls += twice;
    }

    static void waits() throws InterruptedException {
        for (long i = 0; i < 1_000_000; i++) {
            Thread.sleep(5); // @waits
        }
    }

    public static void main(String[] args) throws Exception {
        Stops stops = new Stops("box");
        List<Integer> numbers = new ArrayList<>(Arrays.asList(3, 5, 8));
        List<Item> items = new ArrayList<>();
        items.add(new Item("a", 2));
        items.add(Item.of("b"));
        Map<String, List<Integer>> groups = new HashMap<>();
        groups.put("odd", numbers);
        Object nothing = null;
        char letter = 'c';
        long big = 1L << 40;
        String text = "one\ntwo";
        String[] words = {"x", "y"};
        System.out.println("ready"); // @main
        for (String what : args) {
            switch (what) {
                case "add": stops.add(1, 2); break;
                case "loop": stops.loop(numbers); break;
                case "stream": stops.stream(numbers); break;
                case "nested": stops.nested(); break;
                case "fields": stops.fields(); break;
                case "calls": stops.calls(); break;
                case "exceptions": stops.exceptions(); break;
                case "threads": threads(); break;
                case "handOff": handOff(); break;
                case "waits": waits(); break;
                case "uncaught": fail("last"); break;
                default: Replaced.main(); break;
            }
            calls++; // @next
        }
        System.out.println("calls " + calls);
    }
}
