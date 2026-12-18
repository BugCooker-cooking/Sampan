package shop.core;

import java.math.BigDecimal;
import java.util.ArrayList;
import java.util.List;

/** An order with its items. */
public class Order {

    public enum State { NEW, PAID, SHIPPED }

    private final long id;
    private final List<Item> items = new ArrayList<>();
    private State state = State.NEW;

    public Order(long id) {
        this.id = id;
    }

    public long getId() {
        return id;
    }

    public State getState() {
        return state;
    }

    public List<Item> getItems() {
        return items;
    }

    public Order add(String name, String price, int count) {
        items.add(new Item(name, new BigDecimal(price), count));
        return this;
    }

    /**
     * The sum of all items.
     *
     * @return never {@code null}
     */
    public BigDecimal total() {
        return items.stream().map(Item::total).reduce(BigDecimal.ZERO, BigDecimal::add);
    }

    void pay() {
        state = State.PAID;
    }

    public static class Item {
        private final String name;
        private final BigDecimal price;
        private final int count;

        Item(String name, BigDecimal price, int count) {
            this.name = name;
            this.price = price;
            this.count = count;
        }

        public String getName() {
            return name;
        }

        BigDecimal total() {
            return price.multiply(BigDecimal.valueOf(count));
        }
    }
}
