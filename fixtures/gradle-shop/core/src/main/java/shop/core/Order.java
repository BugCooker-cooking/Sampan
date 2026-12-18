package shop.core;

import java.math.BigDecimal;
import java.util.ArrayList;
import java.util.List;

/** An order with its items. */
public class Order {

    private final List<BigDecimal> prices = new ArrayList<>();
    private boolean paid;

    public Order add(String price, int count) {
        for (int i = 0; i < count; i++) {
            prices.add(new BigDecimal(price));
        }
        return this;
    }

    public BigDecimal total() {
        return prices.stream().reduce(BigDecimal.ZERO, BigDecimal::add);
    }

    public void pay() {
        paid = true;
    }

    public boolean isPaid() {
        return paid;
    }
}
